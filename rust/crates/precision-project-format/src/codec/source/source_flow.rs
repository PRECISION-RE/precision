use std::convert::Infallible;
use std::ops::ControlFlow;

use crate::codec::SourceError;

/// Outcome of a source walk that a checkpoint may stop: its value, or the original source refusal.
pub(in crate::codec) type SourceFlow<Value, Admission, Checkpoint = Infallible> =
    Result<ControlFlow<(), Value>, SourceError<Admission, Infallible, Checkpoint>>;
