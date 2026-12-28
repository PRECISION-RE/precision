use std::collections::BTreeSet;

use super::refused_paths::is_refused;
use precision_attribution::TrackedAttribution;
use precision_claims::Element;
use precision_project_format::{ConflictFile, HeldFileWait, MergeReviewFile, MergeReviewPath};
use precision_project_format::{EntityFile, EntityPath, StoredEvidence, TreeImport};
use precision_store::{Store, StoreRead};

use super::draft::Draft;
use super::journal::Journal;
use crate::constants::ENTITIES_TABLE;
use crate::entry::{
    ConflictChange, EntityChange, EvidenceChange, ManifestChange, MergeReviewChange, OperationKind,
};
use crate::error::JournalError;
use crate::outcome::AppendOutcome;
use crate::revision::RevisionName;
use crate::tables::{
    element_from_key, holds_evidence, pair_imported_files, read_conflicts, read_entity,
    read_manifest, read_merge_reviews,
};

impl<S: Store> Journal<S> {
    /// Imports into the journal what the tree holds that the journal does not: the changes made by a command
    /// such as `git checkout` or `git merge` while the project was not open.
    ///
    /// The difference between the index and the files of `import`, the manifest included, becomes one entry
    /// attributed to `attribution`.
    /// A file that did not import is left alone: the index keeps the last good content of its element, and the
    /// caller reports the file. Nothing is written to the tree, which already holds the content.
    ///
    /// A nested source stop returns `ControlFlow::Break` before committing an entry.
    ///
    /// # Errors
    ///
    /// The errors of [`Journal::append`].
    pub fn import_external(
        &self,
        import: &TreeImport,
        base: Option<RevisionName>,
        attribution: TrackedAttribution,
    ) -> Result<std::ops::ControlFlow<(), AppendOutcome>, JournalError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let started = self.clock.now();
        let _turn = Self::lock(&self.sequencer);
        let writer = self.writer_for_mutation()?;
        let refused: BTreeSet<&str> = import
            .rejected()
            .iter()
            .map(precision_project_format::RejectedFile::path)
            .collect();
        let mut elements: BTreeSet<Element> = import.entities().keys().copied().collect();
        for entry in writer.scan_from(ENTITIES_TABLE, &[], usize::MAX)? {
            elements.extend(element_from_key(entry.key()));
        }
        let mut changes = Vec::new();
        for element in &elements {
            if is_refused(&refused, &EntityPath::for_element(*element).relative_path()) {
                continue;
            }
            let before = read_entity(&writer, *element, &self.bounds)?;
            let after = import
                .entities()
                .get(element)
                .cloned()
                .unwrap_or_else(|| EntityFile::empty(*element));
            if before != after {
                changes.push(EntityChange::between(&before, &after));
            }
        }
        let mut conflicts = Vec::new();
        for (conflict, before, after) in pair_imported_files(
            read_conflicts(&writer, &self.bounds)?,
            import.conflicts(),
            ConflictFile::conflict,
            ConflictFile::empty,
        ) {
            let path = precision_project_format::ConflictPath::for_conflict(conflict);
            if is_refused(&refused, &path.relative_path()) {
                continue;
            }
            if before != after {
                conflicts.push(ConflictChange::between(&before, &after));
            }
        }
        let indexed = read_manifest(&writer, &self.bounds, &self.format_version)?;
        let manifest = (import.manifest() != &indexed)
            .then(|| ManifestChange::between(indexed, import.manifest().clone()));
        let merge_reviews = imported_merge_reviews(&writer, import, &refused, &self.bounds)?;
        let evidence = imported_evidence(&writer, import)?;
        if changes.is_empty()
            && conflicts.is_empty()
            && merge_reviews.is_empty()
            && evidence.is_empty()
            && manifest.is_none()
        {
            return Ok(std::ops::ControlFlow::Continue(AppendOutcome::Unchanged));
        }
        let draft = Draft::builder()
            .maybe_base(base)
            .attribution(attribution)
            .operation(OperationKind::ExternalImport)
            .changes(changes)
            .conflicts(conflicts)
            .merge_reviews(merge_reviews)
            .evidence(evidence)
            .maybe_manifest(manifest)
            .build();
        self.commit_entry(writer, draft, started, &mut HeldFileWait::default())
    }
}

/// Evidence files of the tree the journal does not hold yet, each added once.
fn imported_evidence(
    reader: &impl StoreRead,
    import: &TreeImport,
) -> Result<Vec<EvidenceChange>, JournalError> {
    let mut evidence = Vec::new();
    for bytes in import.evidence().values() {
        let address = StoredEvidence::address_of(bytes);
        if !holds_evidence(reader, address, bytes)? {
            evidence.push(EvidenceChange::from_bytes(bytes));
        }
    }
    Ok(evidence)
}

fn imported_merge_reviews(
    reader: &impl StoreRead,
    import: &TreeImport,
    refused: &BTreeSet<&str>,
    bounds: &precision_resource_bounds::ResourceBounds,
) -> Result<Vec<MergeReviewChange>, JournalError> {
    let mut changes = Vec::new();
    for (record, before, after) in pair_imported_files(
        read_merge_reviews(reader, bounds)?,
        import.merge_reviews(),
        MergeReviewFile::record,
        MergeReviewFile::empty,
    ) {
        let path = MergeReviewPath::for_record(record);
        if !is_refused(refused, &path.relative_path()) && before != after {
            changes.push(MergeReviewChange::between(&before, &after));
        }
    }
    Ok(changes)
}
