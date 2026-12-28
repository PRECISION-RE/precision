use precision_project_format::{EntityPath, EvidencePath, ProjectFile};

use crate::JournalError;
use crate::digest::ContentDigest;
use crate::entry::JournalEntry;

/// A file one entry changes, with the digests of the content it replaces and the content it writes.
#[derive(Debug, Clone, Copy)]
pub(super) struct ChangedFile {
    pub(super) file: ProjectFile,
    pub(super) before: ContentDigest,
    pub(super) after: ContentDigest,
}

/// Every file `entry` changes, entities then review families, evidence and the manifest.
pub(super) fn changed_files(entry: &JournalEntry) -> Result<Vec<ChangedFile>, JournalError> {
    let mut files = Vec::with_capacity(
        entry.changes().len()
            + entry.conflicts().len()
            + entry.merge_reviews().len()
            + entry.evidence().len()
            + 1,
    );
    visit_index_changes(entry, |change| {
        files.push(change);
        Ok(())
    })?;
    for change in entry.evidence() {
        files.push(ChangedFile {
            file: ProjectFile::Evidence(EvidencePath::for_address(change.address())),
            // The address names the bytes: the file is new, or already holds them.
            before: ContentDigest::of(&[]),
            after: ContentDigest::of(change.bytes()),
        });
    }
    if let Some(change) = entry.manifest() {
        files.push(ChangedFile {
            file: ProjectFile::Manifest,
            before: change.before_digest()?,
            after: change.after_digest()?,
        });
    }
    Ok(files)
}

/// Enumerate changes to the three keyed mutable tables without collecting their descriptors.
pub(super) fn visit_index_changes(
    entry: &JournalEntry,
    mut visit: impl FnMut(ChangedFile) -> Result<(), JournalError>,
) -> Result<(), JournalError> {
    for change in entry.changes() {
        visit(ChangedFile {
            file: ProjectFile::Entity(EntityPath::for_element(change.element())),
            before: change.before_digest()?,
            after: change.after_digest()?,
        })?;
    }
    for change in entry.conflicts() {
        visit(ChangedFile {
            file: ProjectFile::Conflict(change.after_file()?.path()),
            before: change.before_digest()?,
            after: change.after_digest()?,
        })?;
    }
    for change in entry.merge_reviews() {
        visit(ChangedFile {
            file: ProjectFile::MergeReview(change.after_file()?.path()),
            before: change.before_digest()?,
            after: change.after_digest()?,
        })?;
    }
    Ok(())
}
