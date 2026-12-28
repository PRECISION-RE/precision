use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

use precision_claims::EvidenceAddress;
use precision_project_format::{
    EntityPath, EvidenceFileError, EvidencePath, FormatVersion, ProjectFile, ProjectManifest,
};
use precision_resource_bounds::{ResourceBound, ResourceBounds};
use precision_store::StoreRead;

use super::super::changed_file::{ChangedFile, visit_index_changes};
use crate::{ContentDigest, JournalEntry, JournalError, Sequence};

/// Digest and position of the final nonempty image. Neither retains file bytes.
#[derive(Clone, Copy)]
struct LastImage {
    digest: ContentDigest,
    sequence: Sequence,
}

/// Only expected identities survive the first history walk. No owned entry crosses callbacks.
struct CheckpointCut<'tree> {
    tree: &'tree mut BTreeMap<ProjectFile, Vec<u8>>,
    through: Sequence,
    latest: BTreeMap<ProjectFile, LastImage>,
    absent: BTreeSet<ProjectFile>,
    additions: BTreeMap<EvidenceAddress, Sequence>,
    bounds: &'tree ResourceBounds,
    held: u64,
}

pub(super) fn restore(
    reader: &impl StoreRead,
    bounds: &ResourceBounds,
    supported: &FormatVersion,
    through: Sequence,
    tree: &mut BTreeMap<ProjectFile, Vec<u8>>,
) -> Result<(), JournalError> {
    let mut cut = CheckpointCut {
        tree,
        through,
        latest: BTreeMap::new(),
        absent: BTreeSet::new(),
        additions: BTreeMap::new(),
        bounds,
        held: 0,
    };
    let last = crate::tables::visit_entries(reader, bounds, Sequence::NONE, 0, |entry| {
        cut.observe(entry)?;
        Ok(cut.held)
    })?;
    cut.check_index(reader, supported)?;
    // The usual tip export is complete. For an older cut only its suffix needs a second walk.
    // The same snapshot supplies both walks, with no live index descriptors left at this point.
    if through < last {
        let first = through.next().ok_or(JournalError::SequenceExhausted)?;
        crate::tables::visit_entries(reader, bounds, first, cut.held, |entry| {
            cut.restore_preimages(entry)?;
            Ok(cut.held)
        })?;
    }
    cut.write_evidence(reader)
}

impl CheckpointCut<'_> {
    fn known(&self, path: &ProjectFile) -> bool {
        self.tree.contains_key(path) || self.absent.contains(path)
    }

    fn charge(&mut self, additional: u64) -> Result<(), JournalError> {
        self.held = self
            .bounds
            .checked_total(ResourceBound::PassMemory, self.held, additional)?;
        Ok(())
    }

    fn copy(&mut self, path: ProjectFile, bytes: &[u8]) -> Result<(), JournalError> {
        let file = crate::tables::copy_index_bytes(bytes, self.bounds, self.held)?;
        self.held += file.len() as u64;
        self.tree.insert(path, file);
        Ok(())
    }

    fn restore_file(&mut self, path: ProjectFile, bytes: Vec<u8>) -> Result<(), JournalError> {
        if bytes.is_empty() {
            self.charge(size_of::<ProjectFile>() as u64)?;
            self.absent.insert(path);
        } else {
            self.charge(bytes.len() as u64)?;
            self.tree.insert(path, bytes);
        }
        Ok(())
    }

    fn observe(&mut self, entry: &JournalEntry) -> Result<(), JournalError> {
        for change in entry.evidence() {
            if let Entry::Vacant(slot) = self.additions.entry(change.address()) {
                self.held = self.bounds.checked_total(
                    ResourceBound::PassMemory,
                    self.held,
                    size_of::<(EvidenceAddress, Sequence)>() as u64,
                )?;
                slot.insert(entry.sequence());
            }
        }
        visit_index_changes(entry, |change| self.record(entry.sequence(), change))?;
        if let Some(manifest) = entry.manifest() {
            self.record(
                entry.sequence(),
                ChangedFile {
                    file: ProjectFile::Manifest,
                    before: manifest.before_digest()?,
                    after: manifest.after_digest()?,
                },
            )?;
        }
        Ok(())
    }

    fn record(&mut self, sequence: Sequence, change: ChangedFile) -> Result<(), JournalError> {
        let ChangedFile {
            file,
            before,
            after,
        } = change;
        let empty = ContentDigest::of(&[]);
        let previous = self.latest.get(&file);
        // The first manifest comes from the format in which the project was created.
        let expected = previous.map_or_else(
            || {
                if file == ProjectFile::Manifest {
                    before
                } else {
                    empty
                }
            },
            |last| last.digest,
        );
        if before != expected {
            return Err(JournalError::HistoryImageMismatch { sequence, file });
        }
        if after == empty {
            let _ = self.take_image(file);
        } else {
            if previous.is_none() {
                self.charge(size_of::<(ProjectFile, LastImage)>() as u64)?;
            }
            self.latest.insert(
                file,
                LastImage {
                    digest: after,
                    sequence,
                },
            );
        }
        Ok(())
    }

    fn take_image(&mut self, file: ProjectFile) -> Option<LastImage> {
        let image = self.latest.remove(&file)?;
        self.held -= size_of::<(ProjectFile, LastImage)>() as u64;
        Some(image)
    }

    fn check_index(
        &mut self,
        reader: &impl StoreRead,
        supported: &FormatVersion,
    ) -> Result<(), JournalError> {
        let manifest = crate::tables::visit_current_files(
            reader,
            self.bounds,
            supported,
            self.held,
            |file, bytes| {
                let Some(expected) = self.take_image(file) else {
                    // Early project formats could seed the initial manifest before the first entry.
                    // Once the journal records a manifest its last image is mandatory.
                    if file == ProjectFile::Manifest {
                        self.copy(file, bytes)?;
                        return Ok(self.held);
                    }
                    return Err(JournalError::IndexImageMismatch { file });
                };
                if expected.digest != ContentDigest::of(bytes) {
                    return Err(JournalError::IndexImageMismatch { file });
                }
                if expected.sequence <= self.through {
                    self.copy(file, bytes)?;
                }
                Ok(self.held)
            },
        )?;
        if let Some((&file, _)) = self.latest.first_key_value() {
            return Err(JournalError::IndexImageMismatch { file });
        }
        if !manifest {
            let initial = ProjectManifest::builder().format(supported.clone()).build();
            self.restore_file(
                ProjectFile::Manifest,
                initial.to_bytes_bounded(self.bounds)?,
            )?;
        }
        Ok(())
    }

    fn restore_preimages(&mut self, entry: &JournalEntry) -> Result<(), JournalError> {
        for change in entry.changes() {
            let path = ProjectFile::Entity(EntityPath::for_element(change.element()));
            if !self.known(&path) {
                let before = change.before_file()?;
                self.restore_file(path, before.to_bytes_bounded(self.bounds)?)?;
            }
        }
        for change in entry.conflicts() {
            let before = change.before_file()?;
            let path = ProjectFile::Conflict(before.path());
            if !self.known(&path) {
                self.restore_file(path, before.to_bytes_bounded(self.bounds)?)?;
            }
        }
        for change in entry.merge_reviews() {
            let before = change.before_file()?;
            let path = ProjectFile::MergeReview(before.path());
            if !self.known(&path) {
                self.restore_file(path, before.to_bytes_bounded(self.bounds)?)?;
            }
        }
        if let Some(change) = entry.manifest()
            && !self.known(&ProjectFile::Manifest)
        {
            self.restore_file(
                ProjectFile::Manifest,
                change.before().to_bytes_bounded(self.bounds)?,
            )?;
        }
        Ok(())
    }

    fn write_evidence(mut self, reader: &impl StoreRead) -> Result<(), JournalError> {
        self.held -= self.absent.len() as u64 * size_of::<ProjectFile>() as u64;
        self.absent.clear();
        crate::tables::visit_evidence(reader, self.bounds, |address, bytes| {
            let first = self
                .additions
                .remove(&address)
                .ok_or(JournalError::UnrecordedEvidence { address })?;
            self.held -= size_of::<(EvidenceAddress, Sequence)>() as u64;
            if first <= self.through {
                let path = ProjectFile::Evidence(EvidencePath::for_address(address));
                self.copy(path, bytes)?;
            }
            Ok(())
        })?;
        if let Some((address, _)) = self.additions.pop_first() {
            return Err(EvidenceFileError::Missing { address }.into());
        }
        Ok(())
    }
}
