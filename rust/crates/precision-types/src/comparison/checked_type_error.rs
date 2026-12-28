/// A checked type-graph traversal stopped or could not allocate admitted backing.
#[derive(Debug, thiserror::Error)]
pub enum CheckedTypeError<E: std::error::Error + 'static> {
    /// Original caller admission or checkpoint refusal.
    #[error("type traversal was stopped")]
    Stopped(#[source] E),
    /// Allocation refused after the caller admitted the requested backing.
    #[error("type traversal could not allocate its backing")]
    Allocation(#[source] std::collections::TryReserveError),
    /// The caller returned a count other than the next representable entry count.
    #[error("entry count {current} cannot advance to {returned}")]
    InvalidIncrement {
        /// Existing entry count.
        current: usize,
        /// Count returned by the admission owner.
        returned: usize,
    },
    /// The supplied graph is not strictly ordered by type identity.
    #[error("type graph is not strictly ordered at entry {index}")]
    GraphNotOrdered {
        /// Index of the out-of-order entry.
        index: usize,
    },
}
