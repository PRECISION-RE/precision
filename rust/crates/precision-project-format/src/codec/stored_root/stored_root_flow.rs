use std::convert::Infallible;
use std::ops::ControlFlow;

use super::StoredRootError;

/// Outcome of a stored-root operation that a checkpoint may stop: its value, or the refusal of the stored bytes.
pub(in crate::codec) type StoredRootFlow<Value, Admission, Domain, Checkpoint = Infallible> =
    Result<ControlFlow<(), Value>, StoredRootError<Admission, Domain, Checkpoint>>;
