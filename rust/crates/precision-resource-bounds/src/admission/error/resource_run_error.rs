use thiserror::Error;

use crate::{ResourceBound, ResourceBoundError};

/// Typed resource or declaration refusal of an execution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ResourceRunError {
    /// The producer read a resource absent from its declaration.
    #[error("the run did not declare resource bound {bound}")]
    Undeclared {
        /// Resource the producer attempted to consume.
        bound: ResourceBound,
    },
    /// A whole-run capacity was requested as a per-item outcome.
    #[error("resource bound {bound} is not declared in content identity")]
    IdentityRequired {
        /// Resource whose declared role forbids per-item continuation.
        bound: ResourceBound,
    },
    /// A non-byte bound cannot fund a prepaid payload capacity.
    #[error("resource bound {bound} does not measure payload bytes")]
    PayloadUnitRequired {
        /// Resource requested as a byte capacity.
        bound: ResourceBound,
    },
    /// The external deadline differs from the run's declared time budget.
    #[error("external deadline uses {supplied:?}, configured duration is {configured:?}")]
    TimeBudgetMismatch {
        /// Declared duration represented exactly.
        configured: std::time::Duration,
        /// Duration of the supplied deadline.
        supplied: std::time::Duration,
    },
    /// Another clock or starting instant attempted to replace the original deadline.
    #[error("the execution already has a different original deadline")]
    DeadlineOriginMismatch,
    /// A live reservation belongs to another memory account or run.
    #[error("live memory reservation belongs to a different account")]
    MemoryAccountMismatch,
    /// Entry usage belongs to a different original account.
    #[error("entry usage belongs to a different account")]
    EntryAccountMismatch,
    /// Admission retained the exact resource failure.
    #[error("{0}")]
    Resource(#[from] ResourceBoundError),
    /// An external observer stopped the complete run for a declared resource.
    #[error("the complete run stopped at resource bound {bound}")]
    Stopped {
        /// Resource exhausted by the external observer.
        bound: ResourceBound,
    },
}
