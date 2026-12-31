//! The refusals of what a project brought from somewhere else, wherever they stand in the chain of causes.

use std::error::Error;
use std::iter::successors;

use connectrpc::ErrorCode;
use precision_no_follow::LinkRefused;
use precision_project::ProjectError;
use precision_version_control::VersionControlError;

use super::constants::{
    BROKEN_ENTRY_REMEDY, ENCLOSING_REPOSITORY_REMEDY, FOREIGN_REPOSITORY_REMEDY, LINKED_REMEDY,
    TRACKED_STATE_REMEDY,
};

/// The code of such a refusal and what a caller does with it.
pub(super) fn of(error: &(dyn Error + 'static)) -> Option<(ErrorCode, &'static str)> {
    if LinkRefused::found_in(error).is_some() {
        return Some((ErrorCode::FailedPrecondition, LINKED_REMEDY));
    }
    successors(Some(error), |&cause| cause.source()).find_map(|cause| {
        if let Some(
            ProjectError::LocalStateTracked { .. } | ProjectError::LocalStateRepository { .. },
        ) = cause.downcast_ref()
        {
            return Some((ErrorCode::FailedPrecondition, TRACKED_STATE_REMEDY));
        }
        match cause.downcast_ref() {
            Some(VersionControlError::RepositoryNotOwned { .. }) => {
                Some((ErrorCode::PermissionDenied, FOREIGN_REPOSITORY_REMEDY))
            }
            Some(VersionControlError::RepositoryEntryBroken { .. }) => {
                Some((ErrorCode::FailedPrecondition, BROKEN_ENTRY_REMEDY))
            }
            Some(VersionControlError::EnclosingRepository { .. }) => {
                Some((ErrorCode::FailedPrecondition, ENCLOSING_REPOSITORY_REMEDY))
            }
            _ => None,
        }
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use connectrpc::ErrorCode;
    #[cfg(unix)]
    use precision_journal::JournalError;
    use precision_operations::OperationError;
    use precision_project::ProjectError;
    use precision_version_control::VersionControlError;

    use crate::errors::ErrorCodes;

    /// A link met in a folder that a test makes, as a session would meet one brought by a pull.
    #[cfg(unix)]
    fn linked() -> precision_no_follow::LinkRefused {
        let folder = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink("elsewhere", folder.path().join("precision")).unwrap();
        match precision_no_follow::look(folder.path(), "precision") {
            Err(precision_no_follow::LookError::Linked(refused)) => refused,
            other => panic!("the link was not refused: {other:?}"),
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_a_failed_precondition_from_the_journal_the_project_and_version_control() {
        for error in [
            OperationError::Journal(JournalError::Linked(linked())),
            OperationError::from(ProjectError::Linked(linked())),
            OperationError::from(ProjectError::Journal(JournalError::Linked(linked()))),
            OperationError::VersionControl(VersionControlError::Linked(linked())),
        ] {
            assert_eq!(
                ErrorCodes::code(&error),
                ErrorCode::FailedPrecondition,
                "{error:?}"
            );
            let refusal = ErrorCodes::of(error);
            assert!(refusal.message.unwrap().contains("precision is a link"));
        }
    }

    #[test]
    fn a_tracked_local_state_is_a_failed_precondition_that_names_it() {
        let error = OperationError::from(ProjectError::LocalStateTracked {
            state: PathBuf::from("work/.precision"),
            tracked: Vec::new(),
        });
        assert_eq!(ErrorCodes::code(&error), ErrorCode::FailedPrecondition);
        assert!(
            ErrorCodes::of(error)
                .message
                .unwrap()
                .contains(".precision")
        );
    }

    #[test]
    fn a_local_state_that_holds_a_repository_and_an_unjudged_one_above_are_failed_preconditions() {
        for error in [
            OperationError::from(ProjectError::LocalStateRepository {
                state: PathBuf::from("work/.precision"),
            }),
            OperationError::VersionControl(VersionControlError::RepositoryEntryBroken {
                entry: PathBuf::from("work/.git"),
                source: "no repository".into(),
            }),
            OperationError::VersionControl(VersionControlError::EnclosingRepository {
                path: PathBuf::from("work"),
                source: "a tree".into(),
            }),
        ] {
            assert_eq!(
                ErrorCodes::code(&error),
                ErrorCode::FailedPrecondition,
                "{error:?}"
            );
            assert!(ErrorCodes::of(error).message.unwrap().contains("work"));
        }
    }

    #[test]
    fn a_repository_of_another_account_is_a_permission_denied() {
        for error in [
            OperationError::from(ProjectError::VersionControl(
                VersionControlError::RepositoryNotOwned {
                    path: PathBuf::from("work"),
                },
            )),
            OperationError::VersionControl(VersionControlError::RepositoryNotOwned {
                path: PathBuf::from("work"),
            }),
        ] {
            assert_eq!(
                ErrorCodes::code(&error),
                ErrorCode::PermissionDenied,
                "{error:?}"
            );
            assert!(
                ErrorCodes::of(error)
                    .message
                    .unwrap()
                    .contains("another account")
            );
        }
    }
}
