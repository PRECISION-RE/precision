use precision_version_control::RevisionId;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::MergeFileRefusal;
use crate::{HistoricalMergeError, MergeRecordError, MergeSide};

/// Portable historical failure context; backend causes remain owned by the runtime refusal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Error)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum HistoricalMergeFailure {
    /// Historical project scope has no manifest.
    #[error("historical project at {revision} has no manifest")]
    ManifestAbsent {
        /// Original evaluated merge.
        revision: RevisionId,
    },
    /// Canonical file evaluation failed.
    #[error("historical file {path:?} at {revision} is refused")]
    FileEvaluation {
        /// Original evaluated merge.
        revision: RevisionId,
        /// Original canonical file.
        path: String,
        /// Original canonical family, phase and side.
        #[source]
        source: MergeFileRefusal,
    },
    /// Complete project findings were refused.
    #[error("historical findings at {revision} are refused")]
    ProjectFindings {
        /// Original evaluated merge.
        revision: RevisionId,
        /// Original canonical admission phase.
        #[source]
        source: MergeFileRefusal,
    },
    /// Original metadata could not be read.
    #[error("historical metadata at {revision} is unavailable")]
    Metadata {
        /// Exact requested commit.
        revision: RevisionId,
    },
    /// Returned metadata describes a different commit.
    #[error("metadata requested at {requested} describes {found}")]
    MetadataRevision {
        /// Exact requested commit.
        requested: RevisionId,
        /// Actual returned identity.
        found: RevisionId,
    },
    /// A real contributor tree could not be read.
    #[error("historical tree at {revision} is unavailable")]
    TreeWalk {
        /// Original contributing revision.
        revision: RevisionId,
    },
    /// An observed path is outside the canonical grammar.
    #[error("historical path {path:?} at {revision} is refused")]
    TreePath {
        /// Original contributing revision.
        revision: RevisionId,
        /// Exact observed path.
        path: String,
    },
    /// A contributor walk stopped early.
    #[error("historical tree walk at {revision} is incomplete")]
    IncompleteTree {
        /// Incompletely observed revision.
        revision: RevisionId,
    },
    /// A requested file was outside the observed domain.
    #[error("historical path {path:?} was not observed")]
    UnobservedPath {
        /// Original requested path.
        path: String,
    },
    /// The original commit is not a merge.
    #[error("historical commit {revision} has only {parents} parents")]
    NotMerge {
        /// Original requested commit.
        revision: RevisionId,
        /// Actual original parent count.
        #[serde(with = "precision_decimal_integer::decimal_string")]
        parents: usize,
    },
    /// A pairwise common-ancestor query failed.
    #[error("historical bases of {first} and {second} are unavailable")]
    PairwiseBase {
        /// Canonically first query identity.
        first: RevisionId,
        /// Canonically second query identity.
        second: RevisionId,
    },
    /// An all-parent common-ancestor query failed.
    #[error("historical octopus base of {parents:?} is unavailable")]
    OctopusBase {
        /// Canonically ordered distinct queried parents.
        parents: Vec<RevisionId>,
    },
    /// Recursive graph queries repeated an unresolved set.
    #[error("historical recursive bases repeat {revisions:?}")]
    RecursiveBaseCycle {
        /// Canonically ordered distinct unresolved identities.
        revisions: Vec<RevisionId>,
    },
    /// A requested path is outside the project grammar.
    #[error("historical path {path:?} is refused")]
    Path {
        /// Exact requested path.
        path: String,
    },
    /// A real file version could not be read.
    #[error("historical file {path:?} at {revision} is unavailable")]
    FileRead {
        /// Original contributing revision.
        revision: RevisionId,
        /// Exact requested path.
        path: String,
    },
    /// A recursive semantic ancestor could not be reconstructed.
    #[error("historical virtual file {path:?} from {parents:?} is refused")]
    VirtualMerge {
        /// Real contributors in side-label order before canonical admission.
        parents: Vec<RevisionId>,
        /// Exact canonical path.
        path: String,
        /// Original canonical family, phase and side.
        #[source]
        source: MergeFileRefusal,
    },
    /// A virtual level had no input versions.
    #[error("a historical virtual merge has no parents")]
    VirtualParentsAbsent,
}

impl From<&HistoricalMergeError> for HistoricalMergeFailure {
    fn from(error: &HistoricalMergeError) -> Self {
        match error {
            HistoricalMergeError::ManifestAbsent { revision } => Self::ManifestAbsent {
                revision: revision.clone(),
            },
            HistoricalMergeError::FileEvaluation {
                revision,
                path,
                source,
            } => Self::FileEvaluation {
                revision: revision.clone(),
                path: path.clone(),
                source: MergeFileRefusal::from(source.as_ref()),
            },
            HistoricalMergeError::ProjectFindings { revision, source } => Self::ProjectFindings {
                revision: revision.clone(),
                source: MergeFileRefusal::from(source.as_ref()),
            },
            HistoricalMergeError::Metadata { revision, .. } => Self::Metadata {
                revision: revision.clone(),
            },
            HistoricalMergeError::MetadataRevision { requested, found } => Self::MetadataRevision {
                requested: requested.clone(),
                found: found.clone(),
            },
            HistoricalMergeError::TreeWalk { revision, .. } => Self::TreeWalk {
                revision: revision.clone(),
            },
            HistoricalMergeError::TreePath { revision, path, .. } => Self::TreePath {
                revision: revision.clone(),
                path: path.clone(),
            },
            HistoricalMergeError::IncompleteTree { revision } => Self::IncompleteTree {
                revision: revision.clone(),
            },
            HistoricalMergeError::UnobservedPath { path } => {
                Self::UnobservedPath { path: path.clone() }
            }
            HistoricalMergeError::NotMerge { revision, parents } => Self::NotMerge {
                revision: revision.clone(),
                parents: *parents,
            },
            HistoricalMergeError::PairwiseBase { first, second, .. } => {
                let mut pair = [first.clone(), second.clone()];
                pair.sort();
                let [first, second] = pair;
                Self::PairwiseBase { first, second }
            }
            HistoricalMergeError::OctopusBase { parents, .. } => Self::OctopusBase {
                parents: canonical_revisions(parents),
            },
            HistoricalMergeError::RecursiveBaseCycle { revisions } => Self::RecursiveBaseCycle {
                revisions: canonical_revisions(revisions),
            },
            HistoricalMergeError::Path { path, .. } => Self::Path { path: path.clone() },
            HistoricalMergeError::FileRead { revision, path, .. } => Self::FileRead {
                revision: revision.clone(),
                path: path.clone(),
            },
            HistoricalMergeError::VirtualMerge {
                parents,
                path,
                source,
            } => Self::VirtualMerge {
                parents: parents.clone(),
                path: path.clone(),
                source: MergeFileRefusal::from(source.as_ref()),
            },
            HistoricalMergeError::VirtualParentsAbsent => Self::VirtualParentsAbsent,
        }
    }
}

impl HistoricalMergeFailure {
    pub(in crate::merge::record) fn normalized(self) -> Result<Self, MergeRecordError> {
        match self {
            Self::PairwiseBase { first, second } if first > second => Ok(Self::PairwiseBase {
                first: second,
                second: first,
            }),
            Self::OctopusBase { parents } => Ok(Self::OctopusBase {
                parents: canonical_revisions(&parents),
            }),
            Self::RecursiveBaseCycle { revisions } => Ok(Self::RecursiveBaseCycle {
                revisions: canonical_revisions(&revisions),
            }),
            Self::VirtualMerge {
                parents,
                path,
                source,
            } => Self::normalize_virtual(&parents, path, source),
            failure => Ok(failure),
        }
    }

    fn normalize_virtual(
        parents: &[RevisionId],
        path: String,
        source: MergeFileRefusal,
    ) -> Result<Self, MergeRecordError> {
        let canonical = canonical_revisions(parents);
        let source = source.try_map_side(|side| {
            if let MergeSide::Parent { index } = side {
                let selected =
                    parents
                        .get(index)
                        .ok_or(MergeRecordError::NotEvaluableVirtualParent {
                            index,
                            parents: parents.len(),
                        })?;
                Ok(MergeSide::Parent {
                    index: canonical.partition_point(|revision| revision < selected),
                })
            } else {
                Ok(side)
            }
        })?;
        Ok(Self::VirtualMerge {
            parents: canonical,
            path,
            source,
        })
    }

    pub(in crate::merge::record) fn validate_original_parent_count(
        &self,
        parents: usize,
    ) -> Result<(), MergeRecordError> {
        if let Self::FileEvaluation { source, .. } | Self::ProjectFindings { source, .. } = self {
            source.try_map_side(|side| {
                if let MergeSide::Parent { index } = side
                    && index >= parents
                {
                    return Err(MergeRecordError::NotEvaluableParent { index, parents });
                }
                Ok(side)
            })?;
        }
        Ok(())
    }

    pub(in crate::merge::record) fn evaluated_revision(&self) -> Option<&RevisionId> {
        match self {
            Self::ManifestAbsent { revision }
            | Self::FileEvaluation { revision, .. }
            | Self::ProjectFindings { revision, .. }
            | Self::Metadata { revision }
            | Self::NotMerge { revision, .. } => Some(revision),
            Self::MetadataRevision { requested, .. } => Some(requested),
            Self::TreeWalk { .. }
            | Self::TreePath { .. }
            | Self::IncompleteTree { .. }
            | Self::UnobservedPath { .. }
            | Self::PairwiseBase { .. }
            | Self::OctopusBase { .. }
            | Self::RecursiveBaseCycle { .. }
            | Self::Path { .. }
            | Self::FileRead { .. }
            | Self::VirtualMerge { .. }
            | Self::VirtualParentsAbsent => None,
        }
    }
}

fn canonical_revisions(revisions: &[RevisionId]) -> Vec<RevisionId> {
    let mut revisions = revisions.to_vec();
    revisions.sort();
    revisions.dedup();
    revisions
}
