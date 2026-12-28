use precision_error_cause::Cause;
use precision_version_control::{RevisionId, VersionControlError};
use thiserror::Error;

use crate::{MergeError, ProjectFileError};

/// Exact metadata, graph, tree, file or semantic failure in historical merge inputs.
#[derive(Debug, Error)]
pub enum HistoricalMergeError {
    /// Historical project content has no canonical manifest in its input domain.
    #[error("historical project at {revision} has no manifest")]
    ManifestAbsent {
        /// Exact evaluated merge without an observed manifest.
        revision: RevisionId,
    },
    /// Canonical file inputs could not be evaluated semantically.
    #[error("cannot evaluate historical merge file {path:?} at {revision}")]
    FileEvaluation {
        /// Original evaluated merge identity.
        revision: RevisionId,
        /// Exact canonical project path.
        path: String,
        /// Original side-labelled semantic failure.
        #[source]
        source: Cause<Box<MergeError>>,
    },
    /// Complete project findings could not be admitted or grouped.
    #[error("cannot admit historical project findings at {revision}")]
    ProjectFindings {
        /// Original evaluated merge identity.
        revision: RevisionId,
        /// Original canonical or resource refusal.
        #[source]
        source: Cause<Box<MergeError>>,
    },
    /// Original commit metadata could not be read.
    #[error("cannot read historical merge metadata at {revision}")]
    Metadata {
        /// Requested exact commit identity.
        revision: RevisionId,
        /// Original metadata failure.
        #[source]
        source: Cause<Box<VersionControlError>>,
    },
    /// A connector returned metadata for a different commit.
    #[error("historical metadata requested at {requested} describes {found}")]
    MetadataRevision {
        /// Requested exact commit identity.
        requested: RevisionId,
        /// Identity actually returned by the connector.
        found: RevisionId,
    },
    /// A contributing real project tree could not be streamed.
    #[error("cannot walk historical project tree at {revision}")]
    TreeWalk {
        /// Exact contributing real revision.
        revision: RevisionId,
        /// Original tree failure.
        #[source]
        source: Cause<Box<VersionControlError>>,
    },
    /// A tree entry does not name a canonical semantic file.
    #[error("historical tree path {path:?} at {revision} is not a canonical project file")]
    TreePath {
        /// Exact contributing real revision.
        revision: RevisionId,
        /// Original observed path.
        path: String,
        /// Original path classification refusal.
        #[source]
        source: ProjectFileError,
    },
    /// A connector stopped before completing a contributing tree.
    #[error("historical project tree walk at {revision} is incomplete")]
    IncompleteTree {
        /// Exact incompletely observed revision.
        revision: RevisionId,
    },
    /// A file request does not belong to the complete historical input domain.
    #[error("path {path:?} was not observed in the historical merge input trees")]
    UnobservedPath {
        /// Original requested path.
        path: String,
    },
    /// Original metadata does not describe a merge commit.
    #[error("historical commit {revision} has only {parents} parents")]
    NotMerge {
        /// Original commit identity.
        revision: RevisionId,
        /// Original parent count.
        parents: usize,
    },
    /// The library could not determine all common ancestors of two revisions.
    #[error("cannot find historical merge bases of {first} and {second}")]
    PairwiseBase {
        /// First queried real revision.
        first: RevisionId,
        /// Second queried real revision.
        second: RevisionId,
        /// Original graph failure.
        #[source]
        source: Cause<Box<VersionControlError>>,
    },
    /// The library could not determine the common octopus ancestor.
    #[error("cannot find the historical octopus base of {parents:?}")]
    OctopusBase {
        /// Complete supplied actual parent identities.
        parents: Vec<RevisionId>,
        /// Original graph failure.
        #[source]
        source: Cause<Box<VersionControlError>>,
    },
    /// Recursive common-ancestor queries repeated an unresolved set.
    #[error("historical recursive merge bases repeat {revisions:?}")]
    RecursiveBaseCycle {
        /// Repeated canonical unresolved ancestor identities.
        revisions: Vec<RevisionId>,
    },
    /// The requested path is not a canonical project file.
    #[error("historical merge path {path:?} is not a canonical project file")]
    Path {
        /// Original requested path.
        path: String,
        /// Original path classification refusal.
        #[source]
        source: ProjectFileError,
    },
    /// Exact revision content could not be read within its byte budget.
    #[error("cannot read historical merge file {path:?} at {revision}")]
    FileRead {
        /// Exact original real revision.
        revision: RevisionId,
        /// Exact requested project path.
        path: String,
        /// Original bounded read failure.
        #[source]
        source: Cause<Box<VersionControlError>>,
    },
    /// A virtual ancestor could not be merged through the canonical file owner.
    #[error("cannot reconstruct historical merge file {path:?} from {parents:?}")]
    VirtualMerge {
        /// Complete canonical real revisions merged at this virtual level.
        parents: Vec<RevisionId>,
        /// Exact canonical project path.
        path: String,
        /// Original canonical or semantic refusal.
        #[source]
        source: Cause<Box<MergeError>>,
    },
    /// An internal virtual level has no real parent versions.
    #[error("a historical virtual merge level has no parent versions")]
    VirtualParentsAbsent,
}
