use std::io;
use std::path::PathBuf;

use precision_bounded_text::TextValueError;
use precision_journal::{JournalError, Sequence};
use precision_no_follow::LinkRefused;
use precision_project_format::{ManifestError, TreeError};
use precision_store::OpenError;
use precision_version_control::{TrackedPath, VersionControlError};
use thiserror::Error;

/// Failure of an operation on a project.
#[derive(Debug, Error)]
pub enum ProjectError {
    /// The original opening resource authority could not be constructed.
    #[error("opening resource authority was refused")]
    OpenAuthority(#[from] precision_resource_bounds::RootResourceScopeError),
    /// The journal failed.
    #[error("the journal failed")]
    Journal(#[from] JournalError),
    /// Version control failed.
    #[error("version control failed")]
    VersionControl(#[from] VersionControlError),
    /// A link stands where a file or a folder of the project belongs.
    #[error("nothing of this project is read or written through a link")]
    Linked(#[source] LinkRefused),
    /// The local state is tracked by a repository, so it can have come with the tree from another machine.
    #[error(
        "the local state {} is tracked by the repository {}, and a tracked local state is not used",
        .state.display(),
        .tracked.first().map_or_else(String::new, |held| held.repository.display().to_string())
    )]
    LocalStateTracked {
        /// The local state of the project.
        state: PathBuf,
        /// What the repositories that hold it track of it.
        tracked: Vec<TrackedPath>,
    },
    /// The local state is a repository or holds one, so it can have come with the tree from another machine.
    #[error("the local state {} holds a repository, and such a local state is not used", .state.display())]
    LocalStateRepository {
        /// The local state of the project.
        state: PathBuf,
    },
    /// The project tree cannot be read.
    #[error("the project tree cannot be read")]
    Tree(#[from] TreeError),
    /// The manifest is refused.
    #[error("the manifest is refused")]
    Manifest(#[from] ManifestError),
    /// The store cannot be opened.
    #[error("the store cannot be opened")]
    Open(#[from] OpenError),
    /// A file or a directory of the project could not be handled.
    #[error("{path} could not be handled")]
    Io {
        /// The file or directory.
        path: PathBuf,
        /// Why it failed.
        #[source]
        source: io::Error,
    },
    /// Another process holds the store, and an operation that needs the sole writer cannot proceed.
    #[error("another process holds the store {path}")]
    StoreHeld {
        /// The store file.
        path: PathBuf,
    },
    /// The directory holds no project and was not asked to create one.
    #[error("{path} is not a project")]
    NotAProject {
        /// The directory.
        path: PathBuf,
    },
    /// A revision name is not acceptable to the journal.
    #[error("a revision name is not acceptable")]
    Revision(#[from] TextValueError),
    /// A checkpoint the crash left half done cannot be finished.
    #[error("the checkpoint {number} left by a crash cannot be finished")]
    CheckpointUnrecoverable {
        /// The checkpoint.
        number: Sequence,
        /// Why it cannot be finished.
        #[source]
        source: VersionControlError,
    },
    /// A checkpoint failed and the intent it left could not be abandoned either.
    ///
    /// The intent waits for the recovery of the next open.
    #[error("the checkpoint {number} failed and its intent could not be abandoned: {abandon}")]
    CheckpointNotAbandoned {
        /// The checkpoint.
        number: Sequence,
        /// Why the intent could not be abandoned.
        abandon: precision_error_cause::Cause<Box<JournalError>>,
        /// The failure of the checkpoint.
        #[source]
        failure: precision_error_cause::Cause<Box<ProjectError>>,
    },
    /// A cut point interrupted the run.
    #[error("the run was interrupted at the cut point {point}")]
    Interrupted {
        /// Name of the point.
        point: String,
    },
}

impl ProjectError {
    /// Whether ordinary replay stopped to let the user review a pending change.
    #[must_use]
    pub fn needs_file_review(&self) -> bool {
        let Self::Journal(error) = self else {
            return false;
        };
        // A command that could not write its entry, or one before it, carries the conflict as its cause.
        std::iter::successors(Some(error), |error| match error {
            JournalError::Unwritten { source, .. }
            | JournalError::PendingEntry { source, .. }
            | JournalError::StillPending { source, .. }
            | JournalError::ChoiceStopped { source, .. } => Some(source),
            _ => None,
        })
        .any(|error| {
            matches!(
                error,
                JournalError::Recovery(_) | JournalError::DivergenceChanged
            )
        })
    }

    /// The entry that a writer which records no command found recorded and not yet in the tree.
    #[must_use]
    pub const fn pending_entry(&self) -> Option<Sequence> {
        match self {
            Self::Journal(JournalError::StillPending { sequence, .. }) => Some(*sequence),
            _ => None,
        }
    }

    /// Whether the store must be reopened before it is used again, see
    /// [`JournalError::requires_store_reopen`].
    #[must_use]
    pub const fn requires_store_reopen(&self) -> bool {
        match self {
            Self::Journal(journal) => journal.requires_store_reopen(),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use super::{JournalError, ProjectError, Sequence};

    #[test]
    fn checkpoint_and_abandon_failures_remain_independent_typed_causes() {
        let primary = Box::new(ProjectError::Io {
            path: "checkpoint".into(),
            source: std::io::Error::other("write refused"),
        });
        let primary_address = std::ptr::from_ref(primary.as_ref());
        let secondary = Box::new(JournalError::NoSuchEntry {
            sequence: Sequence::new(7),
        });
        let secondary_address = std::ptr::from_ref(secondary.as_ref());
        let failure = ProjectError::CheckpointNotAbandoned {
            number: Sequence::new(7),
            abandon: secondary.into(),
            failure: primary.into(),
        };
        let immediate = failure
            .source()
            .unwrap()
            .downcast_ref::<ProjectError>()
            .unwrap();
        assert_eq!(std::ptr::from_ref(immediate), primary_address);
        assert!(!failure.source().unwrap().is::<Box<ProjectError>>());
        assert!(immediate.source().unwrap().is::<std::io::Error>());
        let ProjectError::CheckpointNotAbandoned {
            abandon,
            failure: primary,
            ..
        } = &failure
        else {
            panic!("expected independent checkpoint diagnostics");
        };
        assert_eq!(std::ptr::from_ref(abandon.as_ref()), secondary_address);
        assert_eq!(std::ptr::from_ref(primary.as_ref()), primary_address);
        assert!(
            matches!(abandon.as_ref(), JournalError::NoSuchEntry { sequence }
            if *sequence == Sequence::new(7))
        );
        assert_eq!(
            failure.to_string(),
            "the checkpoint 7 failed and its intent could not be abandoned: the journal holds no entry 7"
        );
    }
}
