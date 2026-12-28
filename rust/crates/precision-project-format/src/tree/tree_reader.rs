use std::fs;
use std::io;
use std::path::Path;

use precision_resource_bounds::ResourceBounds;

use super::bounded_read::read_bounded;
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
    /// Symbolic links are not followed; the tree is read-only.
    ///
    /// # Errors
    ///
    /// [`TreeError`] when the manifest is missing or refused, or a directory cannot be listed.
    pub fn read(self, root: &Path) -> Result<TreeImport, TreeError> {
        let project = root.join(PROJECT_DIRECTORY);
        let manifest = self.read_manifest(&project)?;
        let mut files = TreeFiles::default();
        for (group, remaining_depth) in [
            (ENTITIES_DIRECTORY, ADDRESS_ENTITY_TREE_DEPTH),
            (TYPES_DIRECTORY, TYPE_ENTITY_TREE_DEPTH),
            (CONFLICTS_DIRECTORY, CONFLICT_TREE_DEPTH),
            (EVIDENCE_DIRECTORY, EVIDENCE_TREE_DEPTH),
        ] {
            let directory = project.join(group);
            let relative = format!("{PROJECT_DIRECTORY}{PATH_SEPARATOR}{group}");
            match fs::symlink_metadata(&directory) {
                Ok(metadata) if metadata.is_dir() => {
                    self.walk(&directory, &relative, remaining_depth, &mut files)?;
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

    fn read_manifest(self, project: &Path) -> Result<ProjectManifest, TreeError> {
        let path = project.join(MANIFEST_FILE_NAME);
        let bytes = match read_bounded(&path, self.bounds) {
            Ok(bytes) => bytes,
            Err(ReadError::Io(source)) if source.kind() == io::ErrorKind::NotFound => {
                return Err(TreeError::MissingManifest { path });
            }
            Err(source) => return Err(TreeError::ManifestRead { path, source }),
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
        directory: &Path,
        relative: &str,
        remaining_depth: usize,
        files: &mut TreeFiles,
    ) -> Result<(), TreeError> {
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
            names.push((entry.file_name().to_string_lossy().into_owned(), kind));
        }
        names.sort_by(|left, right| left.0.cmp(&right.0));
        for (name, kind) in names {
            let child_relative = format!("{relative}{PATH_SEPARATOR}{name}");
            let child = directory.join(&name);
            if kind.is_symlink() {
                files.rejected.push(RejectedFile::new(
                    child_relative,
                    RejectionReason::NotARegularFile,
                ));
            } else if kind.is_dir() && MergeReviewPath::is_directory(&child_relative) {
                self.walk(&child, &child_relative, MERGE_REVIEW_TREE_DEPTH, files)?;
            } else if kind.is_dir() && remaining_depth > 1 {
                self.walk(&child, &child_relative, remaining_depth - 1, files)?;
            } else if kind.is_file() && remaining_depth == 1 {
                self.read_file(&child, child_relative, files);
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

    fn read_file(self, path: &Path, relative: String, files: &mut TreeFiles) {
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
        let bytes = match read_bounded(path, self.bounds) {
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
