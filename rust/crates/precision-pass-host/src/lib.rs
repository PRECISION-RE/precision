//! Execution of analysis passes.
//!
//! Identified analysis passes run under panic containment and a cooperative time budget.
//! A refused pass carries its identity in a typed failure and leaves the host available.
//! In-flight identities survive a process crash and disable interrupted passes on restart.
//! Safe mode admits only requested built-in passes.

#![forbid(unsafe_code)]

mod budget;
mod execution;
mod frontier;
mod identity;
mod record;
mod selection;

pub use budget::{
    BudgetPayloadWriter, COLLECTION_OVERHEAD_BYTES, PassBudget, RetainedPayloadReservation,
};
pub use execution::{
    CallCancelled, Cancellation, Deadline, Pass, PassContext, PassFailure, PassFailureKind,
    PassHost, PassReport, PassStop, commit_call_change,
};
pub use frontier::enqueue_once;
pub use identity::{PassIdentity, PassName, PassNameError, PassOrigin};
pub use record::{
    InFlightRecord, InvocationCount, InvocationCountError, MemoryInFlightRecord, RecordError,
};
pub use selection::{PassRefusal, PassSelection, PassTrigger};
