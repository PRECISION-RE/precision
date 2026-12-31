use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::Path;

use precision_no_follow::{Folder, LookError};
use precision_resource_bounds::ResourceBounds;

use super::bounded_read::read_opened;
use super::error::{ReadError, RejectionReason, TreeError};
use super::rejected_file::RejectedFile;
use super::tree_files::TreeFiles;
use super::tree_import::TreeImport;
use crate::StoredEvidence;
use crate::constants::{
    ADDRESS_ENTITY_TREE_DEPTH, CONFLICT_TREE_DEPTH, CONFLICTS_DIRECTORY, ENTITIES_DIRECTORY,
    EVIDENCE_DIRECTORY, EVIDENCE_TREE_DEPTH, MANIFEST_FILE_NAME, MERGE_REVIEW_TREE_DEPTH,
    PATH_SEPARATOR, PROJECT_DIRECTORY, TYPE_ENTITY_TREE_DEPTH, TYPES_DIRECTORY,
};
use crate::entity::EntityFile;
use crate::layout::{EntityPathError, ProjectFile, ProjectFileError};
use crate::manifest::ProjectManifest;
use crate::{
    ConflictFile, ConflictPathError, MergeReviewFile, MergeReviewPath, MergeReviewPathError,
};

/// Reads the project tree under a project root.
#[derive(Debug, Clone, Copy, bon::Builder)]
pub struct TreeReader<'a> {
    bounds: &'a ResourceBounds,
    supported_format: Option<&'a crate::FormatVersion>,
}

impl<'a> TreeReader<'a> {
    /// Reader applying `bounds` to every file it reads.
    #[must_use]
    pub const fn new(bounds: &'a ResourceBounds) -> Self {
        Self {
            bounds,
            supported_format: None,
        }
    }

    /// Apply the coordinator's declared format target to the manifest.
    #[must_use]
    pub const fn with_supported_format(mut self, supported: &'a crate::FormatVersion) -> Self {
        self.supported_format = Some(supported);
        self
    }

    /// Reads the manifest and canonical entity/review files under `root`.
    ///
    /// Each refused file retains its typed reason while other files import.
    /// Links are not followed: every file is read through the folders above it, each held while it is read.
    /// The tree is read-only.
    ///
    /// # Errors
    ///
    /// [`TreeError`] when the manifest is missing or refused, or a directory cannot be listed.
    /// [`TreeError::Linked`] when the project directory or its manifest is a link.
    pub fn read(self, root: &Path) -> Result<TreeImport, TreeError> {
        let directory = root.join(PROJECT_DIRECTORY);
        let missing = || TreeError::MissingManifest {
            path: directory.join(MANIFEST_FILE_NAME),
        };
        let top = match Folder::root(root) {
            Ok(top) => top,
            Err(source) if source.kind() == io::ErrorKind::NotFound => return Err(missing()),
            Err(source) => {
                return Err(TreeError::Directory {
                    path: root.to_path_buf(),
                    source,
                });
            }
        };
        let project = top
            .folder(OsStr::new(PROJECT_DIRECTORY))
            .map_err(|error| Self::not_listed(&directory, error))?
            .ok_or_else(missing)?;
        let manifest = self.read_manifest(&project)?;
        let mut files = TreeFiles::default();
        for (group, remaining_depth) in [
            (ENTITIES_DIRECTORY, ADDRESS_ENTITY_TREE_DEPTH),
            (TYPES_DIRECTORY, TYPE_ENTITY_TREE_DEPTH),
            (CONFLICTS_DIRECTORY, CONFLICT_TREE_DEPTH),
            (EVIDENCE_DIRECTORY, EVIDENCE_TREE_DEPTH),
        ] {
            let directory = project.path().join(group);
            let relative = format!("{PROJECT_DIRECTORY}{PATH_SEPARATOR}{group}");
            match fs::symlink_metadata(&directory) {
                Ok(metadata) if metadata.is_dir() => {
                    if let Some(folder) = project
                        .folder(OsStr::new(group))
                        .map_err(|error| Self::not_listed(&directory, error))?
                    {
                        self.walk(&folder, &relative, remaining_depth, &mut files)?;
                    }
                }
                Ok(_) => files.rejected.push(RejectedFile::new(
                    relative,
                    RejectionReason::NotARegularFile,
                )),
                Err(source) if source.kind() == io::ErrorKind::NotFound => {}
                Err(source) => {
                    return Err(TreeError::Directory {
                        path: directory,
                        source,
                    });
                }
            }
        }
        files
            .rejected
            .sort_by(|left: &RejectedFile, right: &RejectedFile| left.path().cmp(right.path()));
        Ok(TreeImport::builder()
            .manifest(manifest)
            .entities(files.entities)
            .conflicts(files.conflicts)
            .merge_reviews(files.merge_reviews)
            .evidence(files.evidence)
            .rejected(files.rejected)
            .build())
    }

    /// The failure of a folder that was not opened.
    fn not_listed(path: &Path, error: LookError) -> TreeError {
        match error {
            LookError::Linked(refused) => TreeError::Linked(refused),
            LookError::Io { source, .. } => TreeError::Directory {
                path: path.to_path_buf(),
                source,
            },
        }
    }

    /// The bytes of the file `name` of the held folder `folder`.
    fn read_held(self, folder: &Folder, name: &OsStr) -> Result<Vec<u8>, ReadError> {
        match folder.file(name) {
            Ok(Some(file)) => read_opened(&file, self.bounds),
            Ok(None) => Err(ReadError::Io(io::ErrorKind::NotFound.into())),
            Err(error) => Err(ReadError::Io(error.into())),
        }
    }

    fn read_manifest(self, project: &Folder) -> Result<ProjectManifest, TreeError> {
        let path = project.path().join(MANIFEST_FILE_NAME);
        let bytes = match project.file(OsStr::new(MANIFEST_FILE_NAME)) {
            Ok(Some(file)) => match read_opened(&file, self.bounds) {
                Ok(bytes) => bytes,
                Err(source) => return Err(TreeError::ManifestRead { path, source }),
            },
            Ok(None) => return Err(TreeError::MissingManifest { path }),
            Err(LookError::Linked(refused)) => return Err(TreeError::Linked(refused)),
            Err(LookError::Io { source, .. }) => {
                return Err(TreeError::ManifestRead {
                    path,
                    source: ReadError::Io(source),
                });
            }
        };
        ProjectManifest::parse_for_version(
            &bytes,
            self.bounds,
            self.supported_format
                .unwrap_or(&crate::FormatVersion::current()),
        )
        .map_err(|source| TreeError::Manifest { path, source })
    }

    /// Visits one canonical record directory at its grammar-defined remaining depth.
    fn walk(
        self,
        folder: &Folder,
        relative: &str,
        remaining_depth: usize,
        files: &mut TreeFiles,
    ) -> Result<(), TreeError> {
        let directory = folder.path();
        let listing = fs::read_dir(directory).map_err(|source| TreeError::Directory {
            path: directory.to_path_buf(),
            source,
        })?;
        let mut names = Vec::new();
        for entry in listing {
            let entry = entry.map_err(|source| TreeError::Directory {
                path: directory.to_path_buf(),
                source,
            })?;
            let kind = entry.file_type().map_err(|source| TreeError::Directory {
                path: directory.to_path_buf(),
                source,
            })?;
            let file_name = entry.file_name();
            names.push((file_name.to_string_lossy().into_owned(), file_name, kind));
        }
        names.sort_by(|left, right| left.0.cmp(&right.0));
        for (name, file_name, kind) in names {
            let child_relative = format!("{relative}{PATH_SEPARATOR}{name}");
            if kind.is_symlink() {
                files.rejected.push(RejectedFile::new(
                    child_relative,
                    RejectionReason::NotARegularFile,
                ));
            } else if kind.is_dir()
                && (MergeReviewPath::is_directory(&child_relative) || remaining_depth > 1)
            {
                let depth = if MergeReviewPath::is_directory(&child_relative) {
                    MERGE_REVIEW_TREE_DEPTH
                } else {
                    remaining_depth - 1
                };
                let child = directory.join(&file_name);
                if let Some(child) = folder
                    .folder(&file_name)
                    .map_err(|error| Self::not_listed(&child, error))?
                {
                    self.walk(&child, &child_relative, depth, files)?;
                }
            } else if kind.is_file() && remaining_depth == 1 {
                self.read_file(folder, &file_name, child_relative, files);
            } else {
                files.rejected.push(RejectedFile::new(
                    child_relative.clone(),
                    if MergeReviewPath::in_family(&child_relative) {
                        RejectionReason::MergeReviewPath(
                            MergeReviewPathError::NotAMergeReviewPath {
                                path: child_relative,
                            },
                        )
                    } else if relative.split(PATH_SEPARATOR).nth(1) == Some(CONFLICTS_DIRECTORY) {
                        RejectionReason::ConflictPath(ConflictPathError::NotAConflictPath {
                            path: child_relative,
                        })
                    } else {
                        RejectionReason::Path(EntityPathError::NotAnEntityPath {
                            path: child_relative,
                        })
                    },
                ));
            }
        }
        Ok(())
    }

    fn read_file(self, folder: &Folder, name: &OsStr, relative: String, files: &mut TreeFiles) {
        let classified = match ProjectFile::classify(&relative) {
            Ok(file) => file,
            Err(error) => {
                let reason = match error {
                    ProjectFileError::Entity(source) => RejectionReason::Path(source),
                    ProjectFileError::Conflict(source) => RejectionReason::ConflictPath(source),
                    ProjectFileError::MergeReview(source) => {
                        RejectionReason::MergeReviewPath(source)
                    }
                    ProjectFileError::Evidence(source) => RejectionReason::EvidencePath(source),
                };
                files.rejected.push(RejectedFile::new(relative, reason));
                return;
            }
        };
        let bytes = match self.read_held(folder, name) {
            Ok(bytes) => bytes,
            Err(error) => {
                files
                    .rejected
                    .push(RejectedFile::new(relative, RejectionReason::Read(error)));
                return;
            }
        };
        match classified {
            ProjectFile::Entity(entity) => {
                match EntityFile::parse(entity.element(), &bytes, self.bounds) {
                    Ok(file) => {
                        files.entities.insert(entity.element(), file);
                    }
                    Err(source) => files.rejected.push(RejectedFile::new(
                        relative,
                        RejectionReason::Content(source),
                    )),
                }
            }
            ProjectFile::Conflict(conflict) => {
                match ConflictFile::parse(conflict.conflict(), &bytes, self.bounds) {
                    Ok(file) => {
                        files.conflicts.insert(conflict.conflict(), file);
                    }
                    Err(source) => files.rejected.push(RejectedFile::new(
                        relative,
                        RejectionReason::ConflictContent(source),
                    )),
                }
            }
            ProjectFile::Manifest => files.rejected.push(RejectedFile::new(
                relative.clone(),
                RejectionReason::Path(EntityPathError::NotAnEntityPath { path: relative }),
            )),
            ProjectFile::MergeReview(review) => {
                match MergeReviewFile::parse(review.record(), &bytes, self.bounds) {
                    Ok(file) => {
                        files.merge_reviews.insert(review.record(), file);
                    }
                    Err(source) => files.rejected.push(RejectedFile::new(
                        relative,
                        RejectionReason::MergeReviewContent(source),
                    )),
                }
            }
            ProjectFile::Evidence(evidence) => {
                if StoredEvidence::address_of(&bytes) == evidence.address() {
                    files.evidence.insert(evidence, bytes);
                } else {
                    files
                        .rejected
                        .push(RejectedFile::new(relative, RejectionReason::EvidenceDigest));
                }
            }
        }
    }
}
