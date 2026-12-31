use std::error::Error;
use std::io;
use std::path::PathBuf;

use precision_no_follow::{LinkRefused, LookError};
use thiserror::Error;

use crate::checkpoint::JournalSpanError;
use crate::revision::{RevisionId, RevisionIdError};
use crate::support::Capability;

/// Failure of an operation of version control.
#[derive(Debug, Error)]
pub enum VersionControlError {
    /// The implementation does not declare the capability the operation needs.
    #[error("version control does not provide {capability}")]
    Unsupported {
        /// The missing capability.
        capability: Capability,
    },
    /// The directory is not a repository.
    #[error("{path} is not a repository")]
    NotARepository {
        /// The directory.
        path: PathBuf,
    },
    /// The entry that makes the directory a repository leads to none, as git says of it.
    #[error("{entry} leads to no repository, and nothing else in the directory is used as one")]
    RepositoryEntryBroken {
        /// The `.git` of the working tree.
        entry: PathBuf,
        /// What the library found in its place.
        #[source]
        source: Box<dyn Error + Send + Sync>,
    },
    /// Another account owns the repository, and nothing in the protected configuration of git trusts it.
    /// Its hooks and its configuration would run as the user.
    #[error(
        "the repository at {path} belongs to another account, and its hooks and configuration would run as this one"
    )]
    RepositoryNotOwned {
        /// The working tree, as git's `safe.directory` names it.
        path: PathBuf,
    },
    /// A repository above the project holds something that cannot be read as git records it, so what it tracks of
    /// the project is not known.
    #[error(
        "the repository at {path}, which holds the project, cannot be read for what it tracks of it"
    )]
    EnclosingRepository {
        /// Its working tree.
        path: PathBuf,
        /// What could not be read.
        #[source]
        source: Box<dyn Error + Send + Sync>,
    },
    /// A file the version control reads or writes is reached through a link.
    #[error("a file of the repository is not reached through a link")]
    Linked(#[source] LinkRefused),
    /// No identity is given or configured to write the commit under.
    #[error("no identity is configured to write the commit under")]
    NoIdentity,
    /// The repository is on a detached head, where a checkpoint has no branch to advance.
    #[error("the repository is on a detached head")]
    DetachedHead,
    /// A hook refused the commit.
    #[error("the {hook} hook refused the commit")]
    HookRefused {
        /// Name of the hook.
        hook: String,
        /// Exit status of the hook, `None` when a signal ended it.
        status: Option<i32>,
        /// What the hook printed.
        output: String,
    },
    /// A hook could not be run.
    #[error("the {hook} hook could not be run")]
    HookFailed {
        /// Name of the hook.
        hook: String,
        /// Why it could not be run.
        #[source]
        source: io::Error,
    },
    /// An object a checkpoint refers to cannot be read: it is missing, truncated or does not decode.
    #[error("the object {object} cannot be read")]
    ObjectUnreadable {
        /// Name of the object.
        object: String,
        /// What the library reported.
        #[source]
        source: Box<dyn Error + Send + Sync>,
    },
    /// An object a checkpoint refers to does not hash to its name.
    #[error("the object {object} does not hash to its name")]
    ObjectHashMismatch {
        /// Name of the object.
        object: String,
    },
    /// The commit of a checkpoint does not hold the tree the checkpoint expects.
    #[error("the commit {commit} does not hold the expected tree")]
    CommitTreeMismatch {
        /// Name of the commit.
        commit: String,
    },
    /// The commit of a checkpoint does not have the parent the checkpoint expects.
    #[error("the commit {commit} does not have the expected parent")]
    CommitParentMismatch {
        /// Name of the commit.
        commit: String,
    },
    /// The journal range trailer of a commit is not a range.
    #[error("the journal range {text:?} of a commit is not a range")]
    MalformedJournalRange {
        /// The text of the trailer.
        text: String,
        /// Why it is not a range.
        #[source]
        source: JournalSpanError,
    },
    /// The evaluation trailer does not name a complete checked revision.
    #[error("the evaluated revision {text:?} of a commit is invalid")]
    MalformedEvaluatedRevision {
        /// Original evaluation trailer value.
        text: String,
        /// Original revision identity refusal.
        #[source]
        source: RevisionIdError,
    },
    /// The branch tip is not where the checkpoint expected it.
    #[error("the branch tip moved: expected {expected:?}, found {found:?}")]
    TipMoved {
        /// Tip the checkpoint was built on.
        expected: Option<RevisionId>,
        /// Tip found.
        found: Option<RevisionId>,
    },
    /// A file of a checkpoint is not at a path inside the project tree.
    #[error("{path:?} is not a path inside the project tree")]
    CheckpointPathRefused {
        /// The path given.
        path: String,
    },
    /// A shallow frontier hides uncertified parent ancestry.
    #[error("historical ancestry beyond {revision} is shallow and uncertified")]
    HistoricalAncestryTruncated {
        /// First uncertified shallow commit reached.
        revision: RevisionId,
    },
    /// A historical read names a path outside the canonical project-tree namespace.
    #[error("{path:?} is not a historical project file path")]
    HistoricalPathRefused {
        /// Rejected repository-relative path.
        path: String,
    },
    /// The historical project directory is not a tree.
    #[error("the project root at {revision} has non-tree mode {mode:o}")]
    HistoricalProjectRootKind {
        /// Requested commit.
        revision: RevisionId,
        /// Original Git tree entry mode.
        mode: u32,
    },
    /// A historical path cannot be represented as exact UTF-8.
    #[error("the historical path {path:?} at {revision} is not UTF-8")]
    HistoricalPathEncoding {
        /// Requested commit.
        revision: RevisionId,
        /// Original repository-relative path bytes.
        path: Vec<u8>,
        /// Original UTF-8 decoding failure.
        #[source]
        source: std::str::Utf8Error,
    },
    /// A historical tree entry is not a regular file.
    #[error("{path:?} at {revision} has non-file mode {mode:o}")]
    HistoricalFileKind {
        /// Requested commit.
        revision: RevisionId,
        /// Requested project path.
        path: String,
        /// Original Git tree entry mode.
        mode: u32,
    },
    /// A historical file exceeds the caller's byte budget.
    #[error("{path:?} at {revision} has {actual_bytes} bytes, exceeding {limit_bytes}")]
    HistoricalFileTooLarge {
        /// Requested commit.
        revision: RevisionId,
        /// Requested project path.
        path: String,
        /// Configured maximum complete file size.
        limit_bytes: u64,
        /// Complete object size reported or read.
        actual_bytes: u64,
    },
    /// A cut point interrupted the run.
    #[error("the run was interrupted at the cut point {point}")]
    Interrupted {
        /// Name of the point.
        point: String,
    },
    /// A file operation failed.
    #[error("the file {path} could not be handled")]
    Io {
        /// The file.
        path: PathBuf,
        /// Why it failed.
        #[source]
        source: io::Error,
    },
    /// The git library failed.
    #[error("git failed to {operation}")]
    Git {
        /// What was attempted.
        operation: &'static str,
        /// What the library reported.
        #[source]
        source: Box<dyn Error + Send + Sync>,
    },
}

/// A look at a file of the repository that found a link, or that the system did not let through.
impl From<LookError> for VersionControlError {
    fn from(error: LookError) -> Self {
        match error {
            LookError::Linked(refused) => Self::Linked(refused),
            LookError::Io { path, source } => Self::Io { path, source },
        }
    }
}

impl VersionControlError {
    /// A git library failure while attempting `operation`.
    pub fn git(operation: &'static str, source: impl Into<Box<dyn Error + Send + Sync>>) -> Self {
        Self::Git {
            operation,
            source: source.into(),
        }
    }
}
