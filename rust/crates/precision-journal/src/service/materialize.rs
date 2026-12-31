use std::io;
use std::path::{Path, PathBuf};

use precision_no_follow::{Held, LookError};
use precision_project_format::constants::PATH_SEPARATOR;
use precision_project_format::{
    EntityPath, EvidencePath, FileChange, FileChangeError, HeldFileWait, ProjectFile, ReadError,
    change_file_over, change_file_preserving, read_bounded, read_held_file, settle_set_aside,
};
use precision_store::Store;

use super::journal::Journal;
#[cfg(feature = "fault-injection")]
use crate::constants::MATERIALIZATION_PARTIAL;
use crate::digest::ContentDigest;
use crate::entry::JournalEntry;
use crate::error::JournalError;
use crate::numbering::Sequence;
use crate::recovery::{DivergedFile, RecoveryConflict};

/// What a file of the tree must hold once an entry is materialized, and what the entry replaces.
pub(super) struct PostImage {
    pub(super) file: ProjectFile,
    /// Digest of the content the entry replaces; a file that does not exist digests as no byte.
    pub(super) before: ContentDigest,
    /// The bytes the file must hold, `None` when it must not exist.
    pub(super) bytes: Option<Vec<u8>>,
}

impl<S: Store> Journal<S> {
    /// The path of `file` under the root of the project, with no link on its way.
    ///
    /// Each read and each write of the journal takes its path from here or from [`Self::path_to_write`].
    /// The folders of the path are held while the returned value lives.
    pub(super) fn path_of(&self, file: ProjectFile) -> Result<Held, JournalError> {
        precision_no_follow::hold(&self.root, Self::relative_of(file))
            .map_err(|error| Self::look_failure(&self.root, error))
    }

    /// [`Self::path_of`] for a file that is about to be written: the folders it misses are made and held too.
    fn path_to_write(&self, file: ProjectFile) -> Result<Held, JournalError> {
        precision_no_follow::hold_for_writing(&self.root, Self::relative_of(file))
            .map_err(|error| Self::look_failure(&self.root, error))
    }

    fn relative_of(file: ProjectFile) -> PathBuf {
        file.relative_path().split(PATH_SEPARATOR).collect()
    }

    /// The failure of a look at a way of the project.
    pub(super) fn look_failure(root: &Path, error: LookError) -> JournalError {
        match error {
            LookError::Linked(refused) => JournalError::Linked(refused),
            LookError::Io { path, source } => JournalError::PhysicalFileRead {
                path: root.join(path),
                source: ReadError::Io(source),
            },
        }
    }

    /// Writes the post-image of every file of `entry` into the tree, one file at a time, waiting within `wait`.
    ///
    /// Each file is replaced atomically and flushed, and one that already holds its post-image is left alone, so
    /// materializing an entry again is harmless.
    /// A file takes the place of another only when that one holds its pre-image or its post-image.
    /// Any other version keeps its name, or stays beside it when the name holds yet another.
    pub(super) fn materialize(
        &self,
        entry: &JournalEntry,
        wait: &mut HeldFileWait,
    ) -> Result<(), JournalError> {
        let images = self.post_images(entry)?;
        let total = images.len();
        for (index, image) in images.into_iter().enumerate() {
            self.write_image(entry.sequence(), &image, None, wait)?;
            if index + 1 < total {
                cut!(self, MATERIALIZATION_PARTIAL);
            }
        }
        Ok(())
    }

    /// Writes the post-image over an accepted version. A reviewed working file is retained.
    pub(super) fn write_image(
        &self,
        sequence: Sequence,
        image: &PostImage,
        reviewed: Option<&DivergedFile>,
        wait: &mut HeldFileWait,
    ) -> Result<Option<PathBuf>, JournalError> {
        let path = match image.bytes {
            Some(_) => self.path_to_write(image.file)?,
            None => self.path_of(image.file)?,
        };
        let digest = |bytes: Option<&[u8]>| ContentDigest::of(bytes.unwrap_or_default());
        let after = digest(image.bytes.as_deref());
        let change = match reviewed {
            Some(file) => change_file_preserving(
                &path,
                image.bytes.as_deref(),
                file.tree(),
                &self.bounds,
                wait,
            ),
            None => change_file_over(&path, image.bytes.as_deref(), &self.bounds, wait, |found| {
                // Asked again here, after the new file is staged and before it takes the name.
                self.path_of(image.file).is_ok() && [image.before, after].contains(&digest(found))
            }),
        }
        .map_err(|failure| Self::change_failure(sequence, &path, failure))?;
        match change {
            FileChange::Made | FileChange::Unneeded => Ok(None),
            FileChange::Preserved { kept } => Ok(Some(kept)),
            FileChange::Refused(_) if reviewed.is_some() => Err(JournalError::DivergenceChanged),
            FileChange::Refused(found) => {
                // A link that appeared is the reason, not the content it leads to.
                self.path_of(image.file)?;
                Err(RecoveryConflict::FileDiverged {
                    sequence,
                    file: image.file,
                    expected_before: image.before,
                    expected_after: after,
                    found: found.as_deref().map(ContentDigest::of),
                }
                .into())
            }
            FileChange::SetAside { kept } => {
                Err(Self::version_kept(sequence, image.file, &path, kept))
            }
        }
    }

    /// The conflict of a version kept beside `path`, the file that `sequence` changes.
    fn version_kept(
        sequence: Sequence,
        file: ProjectFile,
        path: &Path,
        kept: PathBuf,
    ) -> JournalError {
        let vacant = matches!(
            path.symlink_metadata(),
            Err(error) if error.kind() == io::ErrorKind::NotFound
        );
        RecoveryConflict::VersionKept {
            sequence,
            file,
            kept,
            vacant,
        }
        .into()
    }

    /// The failure to change the file at `path` for the entry `sequence`.
    pub(super) fn change_failure(
        sequence: Sequence,
        path: &Path,
        failure: FileChangeError,
    ) -> JournalError {
        match failure {
            FileChangeError::Read(source) => JournalError::PhysicalFileRead {
                path: path.to_owned(),
                source,
            },
            FileChangeError::Change(source) => JournalError::Materialization {
                sequence,
                path: path.to_owned(),
                source,
            },
        }
    }

    /// Judges what a stopped change of `file` for the entry `sequence` set aside, before the file is read.
    ///
    /// `before` and `after` are the digests of the content the entry replaces and writes.
    pub(super) fn settle_file(
        &self,
        sequence: Sequence,
        file: ProjectFile,
        [before, after]: [ContentDigest; 2],
        wait: &mut HeldFileWait,
    ) -> Result<(), JournalError> {
        let path = self.path_of(file)?;
        let digest = |bytes: Option<&[u8]>| ContentDigest::of(bytes.unwrap_or_default());
        let kept = settle_set_aside(
            &path,
            &self.bounds,
            wait,
            |found| [before, after].contains(&digest(found)),
            |found| digest(found) == after,
        )
        .map_err(|failure| Self::change_failure(sequence, &path, failure))?;
        match kept {
            None => Ok(()),
            Some(kept) => Err(Self::version_kept(sequence, file, &path, kept)),
        }
    }

    /// The failure of a command whose entry `sequence` is recorded and could not be written for `source`.
    pub(super) fn unwritten(sequence: Sequence, source: JournalError) -> JournalError {
        match source {
            // A cut stands for a stopped process, which tells its caller nothing about the entry.
            #[cfg(feature = "fault-injection")]
            cut @ JournalError::Cut(_) => cut,
            source => JournalError::Unwritten {
                sequence,
                source: Box::new(source).into(),
            },
        }
    }

    /// Digest of the bytes of `file` in the tree; a file that does not exist digests as no byte.
    pub(super) fn disk_digest(&self, file: ProjectFile) -> Result<ContentDigest, JournalError> {
        let path = self.path_of(file)?;
        let bytes = self.read_physical_file(&path)?;
        Ok(ContentDigest::of(bytes.as_deref().unwrap_or_default()))
    }

    /// The bytes of `file`, read once a program that refuses the read lets go, within `wait`.
    pub(super) fn held_file_bytes(
        &self,
        file: ProjectFile,
        wait: &mut HeldFileWait,
    ) -> Result<Option<Vec<u8>>, JournalError> {
        let path = self.path_of(file)?;
        Self::present(read_held_file(&path, &self.bounds, wait), &path)
    }

    /// The digest found for `file` when it matches none of `accepted`; `None` when it matches one of them.
    pub(super) fn digest_outside(
        &self,
        file: ProjectFile,
        accepted: &[ContentDigest],
    ) -> Result<Option<ContentDigest>, JournalError> {
        let found = self.disk_digest(file)?;
        Ok((!accepted.contains(&found)).then_some(found))
    }

    /// Admits existing physical bytes before comparison or hashing; absent files retain their absence.
    fn read_physical_file(&self, path: &Path) -> Result<Option<Vec<u8>>, JournalError> {
        Self::present(read_bounded(path, &self.bounds), path)
    }

    /// What `read` found at `path`: nothing for a file that does not exist.
    fn present(
        read: Result<Vec<u8>, ReadError>,
        path: &Path,
    ) -> Result<Option<Vec<u8>>, JournalError> {
        match read {
            Ok(bytes) => Ok(Some(bytes)),
            Err(ReadError::Io(source)) if source.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(source) => Err(JournalError::PhysicalFileRead {
                path: path.to_owned(),
                source,
            }),
        }
    }

    /// Canonical postimages in entity, review and manifest order.
    pub(super) fn post_images(&self, entry: &JournalEntry) -> Result<Vec<PostImage>, JournalError> {
        crate::tables::admit_entry(entry, &self.bounds)?;
        let mut images = Vec::with_capacity(
            entry.changes().len() + entry.conflicts().len() + entry.merge_reviews().len() + 1,
        );
        for change in entry.changes() {
            let after = change.after_file()?;
            images.push(PostImage {
                before: change.before_digest()?,
                file: ProjectFile::Entity(EntityPath::for_element(change.element())),
                bytes: if after.is_empty() {
                    None
                } else {
                    Some(after.to_bytes_bounded(&self.bounds)?)
                },
            });
        }
        for change in entry.conflicts() {
            let after = change.after_file()?;
            images.push(PostImage {
                before: change.before_digest()?,
                file: ProjectFile::Conflict(after.path()),
                bytes: if after.is_empty() {
                    None
                } else {
                    Some(after.to_bytes_bounded(&self.bounds)?)
                },
            });
        }
        for change in entry.merge_reviews() {
            let after = change.after_file()?;
            images.push(PostImage {
                before: change.before_digest()?,
                file: ProjectFile::MergeReview(after.path()),
                bytes: if after.is_empty() {
                    None
                } else {
                    Some(after.to_bytes_bounded(&self.bounds)?)
                },
            });
        }
        for change in entry.evidence() {
            images.push(PostImage {
                // The address of an evidence file names its bytes: it is new, or already holds them.
                before: ContentDigest::of(&[]),
                file: ProjectFile::Evidence(EvidencePath::for_address(change.address())),
                bytes: Some(change.bytes().to_vec()),
            });
        }
        if let Some(change) = entry.manifest() {
            images.push(PostImage {
                before: change.before_digest()?,
                file: ProjectFile::Manifest,
                bytes: Some(change.after().to_bytes_bounded(&self.bounds)?),
            });
        }
        Ok(images)
    }
}
