use std::sync::Arc;

use precision_error_cause::Cause;
use precision_version_control::VersionControlError;
use thiserror::Error;

/// The merge driver of the repository could not be registered; the project opens without it.
#[derive(Debug, Clone, Error)]
#[error("the merge driver of the repository could not be registered")]
pub struct MergeDriverRegistrationFailure {
    #[source]
    cause: Cause<Arc<VersionControlError>>,
}

impl From<VersionControlError> for MergeDriverRegistrationFailure {
    fn from(cause: VersionControlError) -> Self {
        Self {
            cause: Arc::new(cause).into(),
        }
    }
}
