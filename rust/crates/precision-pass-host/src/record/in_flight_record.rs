use std::fmt::Debug;

use super::error::RecordError;
use crate::identity::PassIdentity;

/// The durable note of the passes that are running.
///
/// Every invocation begins before execution and ends after its completed outcome.
/// Concurrent invocations retain the identity until the final completion.
/// Interrupted identities remain protected for restart disabling.
/// Durability belongs to the implementation.
pub trait InFlightRecord: Debug + Send + Sync {
    /// Notes that the pass `identity` is about to run.
    ///
    /// The note is durable when this returns, since a crash right after must leave it behind.
    ///
    /// # Errors
    ///
    /// [`RecordError::WriteFailed`] when the note could not be kept; the host then never starts the pass.
    fn begin(&self, identity: &PassIdentity) -> Result<(), RecordError>;

    /// Ends one invocation, clearing its identity only after the final completion.
    ///
    /// # Errors
    ///
    /// [`RecordError::ClearFailed`] when the note could not be cleared.
    fn end(&self, identity: &PassIdentity) -> Result<(), RecordError>;
}
