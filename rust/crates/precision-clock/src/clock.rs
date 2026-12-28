use std::fmt::Debug;
use std::time::Instant;

/// The source of the current instant.
pub trait Clock: Debug + Send + Sync {
    /// The current instant.
    fn now(&self) -> Instant;
}
