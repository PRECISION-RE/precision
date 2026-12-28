use std::collections::BTreeMap;
use std::sync::Arc;

use super::conflict_file_refusal::ConflictFileRefusal;
use super::conflict_snapshot::ConflictSnapshot;
#[cfg(feature = "test-support")]
use super::snapshot_read::read_arbitration_snapshot;
use super::snapshot_read::read_owned_arbitration_snapshot;
use precision_binary_model::InputIdentity;
use precision_claims::{ConflictId, Element};
use precision_project_format::ConflictFile;
use precision_project_format::{
    EntityFile, MergeRecordId, MergeReviewFile, ProjectFile, ProjectManifest,
};
use precision_store::Store;

use super::arbitration_snapshot::ArbitrationSnapshot;
use super::journal::Journal;
use super::selection_headers::SelectionHeaders;
use crate::cache::{CacheConfiguration, CacheIdentity, CacheKey};
use crate::constants::{CHECKPOINTED_KEY, MATERIALIZED_KEY};
use crate::entry::JournalEntry;
use crate::error::JournalError;
use crate::numbering::Sequence;
use crate::tables::{
    last_sequence, read_conflict, read_conflict_listing, read_entities, read_entity, read_entry,
    read_manifest, read_merge_review, read_watermark,
};

mod checkpoint_cut;

impl<S: Store> Journal<S> {
    /// Position of the last entry, [`Sequence::NONE`] for an empty journal.
    ///
    /// # Errors
    ///
    /// The errors of the store.
    pub fn last_sequence(&self) -> Result<Sequence, JournalError> {
        last_sequence(&self.store.read()?, &self.bounds)
    }

    /// Position up to which every entry is in the tree.
    ///
    /// # Errors
    ///
    /// The errors of the store.
    pub fn materialized_through(&self) -> Result<Sequence, JournalError> {
        read_watermark(&self.store.read()?, MATERIALIZED_KEY, &self.bounds)
    }

    /// Position up to which a recorded checkpoint covers the entries.
    ///
    /// # Errors
    ///
    /// The errors of the store.
    pub fn checkpointed_through(&self) -> Result<Sequence, JournalError> {
        read_watermark(&self.store.read()?, CHECKPOINTED_KEY, &self.bounds)
    }

    /// The entry at `sequence`, `None` when the journal holds none.
    ///
    /// # Errors
    ///
    /// The errors of the store and [`JournalError::CorruptRecord`] for an entry that does not parse.
    pub fn entry(&self, sequence: Sequence) -> Result<Option<JournalEntry>, JournalError> {
        read_entry(&self.store.read()?, sequence, &self.bounds)
    }

    /// Up to `limit` entries starting at `first`, the most the journal returns in one read being bounded.
    ///
    /// A subscriber that missed events reads from the sequence number after the last one it saw.
    ///
    /// # Errors
    ///
    /// The errors of the store and [`JournalError::CorruptRecord`] for an entry that does not parse.
    pub fn entries_from(
        &self,
        first: Sequence,
        limit: usize,
    ) -> Result<Vec<JournalEntry>, JournalError> {
        self.read_entries(first, limit)
    }

    /// Current complete entity file, empty when neither claims nor merge evidence remain.
    ///
    /// # Errors
    ///
    /// The errors of the store and [`JournalError::CorruptIndex`].
    pub fn entity(&self, element: Element) -> Result<EntityFile, JournalError> {
        read_entity(&self.store.read()?, element, &self.bounds)
    }

    /// Current immutable review file for a semantic merge record, empty when absent.
    ///
    /// # Errors
    /// Store failures or [`JournalError::CorruptMergeReviewIndex`] with its original file cause.
    pub fn merge_review_file(
        &self,
        record: MergeRecordId,
    ) -> Result<MergeReviewFile, JournalError> {
        read_merge_review(&self.store.read()?, record, &self.bounds)
    }

    /// The current manifest: the last post-image the journal holds, the manifest of a new project when none.
    ///
    /// # Errors
    ///
    /// The errors of the store and [`JournalError::CorruptManifestIndex`].
    pub fn manifest(&self) -> Result<ProjectManifest, JournalError> {
        read_manifest(&self.store.read()?, &self.bounds, &self.format_version)
    }

    /// Every current file, sorted by element, read from one snapshot.
    ///
    /// # Errors
    ///
    /// The errors of the store and [`JournalError::CorruptIndex`].
    pub fn entities(&self) -> Result<Vec<EntityFile>, JournalError> {
        read_entities(&self.store.read()?, &self.bounds)
    }

    /// Manifest, retained entities and generation read from one committed store snapshot.
    /// A nested source stop returns `ControlFlow::Break` without a snapshot.
    ///
    /// # Errors
    /// Store and canonical index errors when the snapshot cannot be read.
    pub fn arbitration_snapshot(
        &self,
    ) -> Result<std::ops::ControlFlow<(), ArbitrationSnapshot>, JournalError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let reader = self.store.read()?;
        read_owned_arbitration_snapshot(
            reader,
            &self.bounds,
            Arc::clone(&self.clock),
            &self.format_version,
        )
        .map(|flow| flow.map_continue(|snapshot| snapshot.with_journal(self.instance)))
    }

    /// The manifest and the namespace headers of one committed store snapshot, with no entity file or item row,
    /// and the analysis revision of that same snapshot.
    ///
    /// The revision names the view the headers were read at, so a decision made from them can be bound to it.
    /// A nested source stop returns `ControlFlow::Break` without headers.
    ///
    /// # Errors
    /// Store, manifest and catalogue root or header refusals.
    pub fn selection_headers(
        &self,
    ) -> Result<std::ops::ControlFlow<(), SelectionHeaders>, JournalError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let reader = self.store.read()?;
        let manifest = crate::tables::read_manifest(&reader, &self.bounds, &self.format_version)?;
        let std::ops::ControlFlow::Continue(read) = crate::derived::read_catalog_view(
            &reader,
            &crate::derived::header_only_parts(),
            manifest.selected_analysis_set(),
            &self.bounds,
        )?
        else {
            return Ok(std::ops::ControlFlow::Break(()));
        };
        let revision = read.revision(crate::tables::last_sequence(&reader, &self.bounds)?);
        let catalog = read.catalog;
        Ok(std::ops::ControlFlow::Continue(SelectionHeaders {
            manifest,
            catalog,
            revision,
        }))
    }

    /// Consumes admitted selected current recipes without constructing historical headers.
    ///
    /// The revision includes the complete canonical census of this same snapshot.
    /// Borrowed recipes and their original workspace remain scoped to each callback.
    /// A nested source stop returns `ControlFlow::Break` before revision construction.
    /// A visitor refusal is returned separately with its original value.
    ///
    /// # Errors
    /// Original manifest, source, callback, resource or store refusal.
    pub fn visit_selected_current_recipes<V>(
        &self,
        context: &precision_pass_host::PassContext,
        visit: impl FnMut(
            &precision_claims::SelectedAnalysis,
            &crate::RecipeSource<'_, '_, '_>,
        ) -> Result<std::ops::ControlFlow<()>, V>,
    ) -> Result<std::ops::ControlFlow<(), Result<crate::AnalysisRevision, V>>, JournalError> {
        let mut checkpoint = || {
            context
                .checkpoint()
                .map_err(crate::DerivedError::from)
                .map_err(JournalError::from)
        };
        if crate::derived::checked_checkpoint(&mut checkpoint)?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let reader = self.store.read()?;
        let manifest = read_manifest(&reader, &self.bounds, &self.format_version)?;
        let std::ops::ControlFlow::Continue(visited) =
            crate::derived::visit_selected_current_recipes(
                &reader,
                manifest.selected_analysis_set(),
                &self.bounds,
                context,
                visit,
            )?
        else {
            return Ok(std::ops::ControlFlow::Break(()));
        };
        let revision = match visited {
            Ok(value) => value,
            Err(source) => return Ok(std::ops::ControlFlow::Continue(Err(source))),
        };
        if crate::derived::checked_checkpoint(&mut checkpoint)?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        Ok(std::ops::ControlFlow::Continue(Ok(revision)))
    }

    /// Scoped access to one committed store snapshot for exact test evidence.
    ///
    /// # Errors
    /// Original store read refusal.
    #[cfg(feature = "test-support")]
    pub fn with_store_read_for_tests<R>(
        &self,
        visitor: impl FnOnce(&S::Reader) -> R,
    ) -> Result<R, JournalError> {
        let reader = self.store.read()?;
        Ok(visitor(&reader))
    }

    /// Complete status evidence of one transaction: the whole catalogue and its producing evidence.
    ///
    /// Test support only: no production path reads the whole catalogue; production reads go through the typed
    /// accessors of the snapshot and the paged listings.
    /// A nested source stop returns `ControlFlow::Break` without a status snapshot.
    ///
    /// # Errors
    /// Original store, canonical index, catalog or resource-attestation refusal.
    #[cfg(feature = "test-support")]
    pub fn complete_analysis_status_for_tests(
        &self,
    ) -> Result<std::ops::ControlFlow<(), super::AnalysisStatusSnapshot>, JournalError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let reader = self.store.read()?;
        let std::ops::ControlFlow::Continue(arbitration) = read_arbitration_snapshot(
            &reader,
            &self.bounds,
            Arc::clone(&self.clock),
            &self.format_version,
        )?
        else {
            return Ok(std::ops::ControlFlow::Break(()));
        };
        let std::ops::ControlFlow::Continue(attestations) = crate::derived::read_attestations(
            &reader,
            arbitration.complete_catalog_for_tests(),
            &self.bounds,
        )?
        else {
            return Ok(std::ops::ControlFlow::Break(()));
        };
        Ok(std::ops::ControlFlow::Continue(
            super::AnalysisStatusSnapshot::builder()
                .arbitration(arbitration)
                .attestations(attestations)
                .build(),
        ))
    }

    /// Complete indexed review file, empty when no history is retained.
    ///
    /// # Errors
    /// Store and canonical review index failures.
    pub fn conflict_file(&self, conflict: ConflictId) -> Result<ConflictFile, JournalError> {
        read_conflict(&self.store.read()?, conflict, &self.bounds)
    }
    /// Coherent current arbitration and complete historical conflict reviews.
    /// A nested source stop returns `ControlFlow::Break` without a conflict snapshot.
    ///
    /// # Errors
    /// Store and canonical input/review index failures.
    pub fn conflict_snapshot(
        &self,
    ) -> Result<std::ops::ControlFlow<(), ConflictSnapshot>, JournalError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let reader = self.store.read()?;
        let (files, refused) = read_conflict_listing(&reader, &self.bounds)?;
        let std::ops::ControlFlow::Continue(arbitration) = read_owned_arbitration_snapshot(
            reader,
            &self.bounds,
            Arc::clone(&self.clock),
            &self.format_version,
        )?
        else {
            return Ok(std::ops::ControlFlow::Break(()));
        };
        Ok(std::ops::ControlFlow::Continue(
            ConflictSnapshot::builder()
                .arbitration(arbitration)
                .files(files)
                .refusals(
                    refused
                        .into_iter()
                        .map(|(conflict, error)| ConflictFileRefusal::new(conflict, error))
                        .collect(),
                )
                .build(),
        ))
    }

    /// The files of the project tree as the entries up to `through` leave them, with their complete content.
    ///
    /// One snapshot supplies the current files, the immutable index and the ordered entries.
    /// Check that each mutable file continues its history and the current index matches its final image.
    /// The first change after the cut provides the earlier bytes. Immutable evidence belongs to the
    /// tree from its first addition, even after undo or a repeated review.
    ///
    /// # Errors
    ///
    /// Store, history or resource errors, corrupt file keys and contents, or a difference
    /// between the history and its mutable or immutable indexes.
    pub fn tree_through(
        &self,
        through: Sequence,
    ) -> Result<BTreeMap<ProjectFile, Vec<u8>>, JournalError> {
        let reader = self.store.read()?;
        let mut tree = BTreeMap::new();
        checkpoint_cut::restore(
            &reader,
            &self.bounds,
            &self.format_version,
            through,
            &mut tree,
        )?;
        Ok(tree)
    }

    /// Cache key of a report over the namespace of `input`, `producer` and `configuration` whose analysis read the
    /// inputs `witness` names, under the current catalogue incarnation.
    /// A nested source stop returns `ControlFlow::Break` without a key.
    ///
    /// # Errors
    ///
    /// Store failures and malformed catalogue or manifest records.
    pub fn cache_key(
        &self,
        input: InputIdentity,
        producer: &precision_claims::Producer,
        configuration: CacheConfiguration,
        witness: InputIdentity,
    ) -> Result<std::ops::ControlFlow<(), CacheKey>, JournalError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let identity = CacheIdentity::builder()
            .input(input)
            .producer(producer.clone())
            .configuration(configuration)
            .build();
        let reader = self.store.read()?;
        let std::ops::ControlFlow::Continue((incarnation, _)) =
            crate::derived::read_catalog_stamp(&reader, &self.bounds)?
        else {
            return Ok(std::ops::ControlFlow::Break(()));
        };
        Ok(std::ops::ControlFlow::Continue(
            CacheKey::builder()
                .identity(identity)
                .incarnation(incarnation)
                .witness(witness)
                .build(),
        ))
    }
}
