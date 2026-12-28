use crate::JournalError;
use precision_claims::ConflictId;

/// A retained review file that a listing could not read, named by its conflict identity.
#[derive(Debug)]
pub struct ConflictFileRefusal {
    conflict: ConflictId,
    error: JournalError,
}
impl ConflictFileRefusal {
    /// Builds the refusal of one conflict's retained review file.
    #[must_use]
    pub const fn new(conflict: ConflictId, error: JournalError) -> Self {
        Self { conflict, error }
    }
    /// Stable identity of the conflict whose review file was refused.
    #[must_use]
    pub const fn conflict(&self) -> ConflictId {
        self.conflict
    }
    /// Typed cause of the refusal, the bound and its limit and attempted size included.
    #[must_use]
    pub const fn error(&self) -> &JournalError {
        &self.error
    }
    /// Gives up the refusal and its typed cause.
    #[must_use]
    pub fn into_error(self) -> JournalError {
        self.error
    }
}
