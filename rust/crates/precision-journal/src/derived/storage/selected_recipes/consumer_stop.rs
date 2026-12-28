use thiserror::Error;

use crate::JournalError;

/// Scoped selected-recipe visitor stop or original journal failure.
#[derive(Debug, Error)]
pub(super) enum ConsumerStop {
    /// Original visitor value remains in its synchronous owner.
    #[error("selected recipe visitor stopped")]
    Consumer,
    /// Original journal failure.
    #[error("selected recipe source refused")]
    Journal(#[from] JournalError),
}
