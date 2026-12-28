use std::convert::Infallible;
use std::ops::ControlFlow;

use crate::codec::ModelSourceError;

/// Outcome of a model replay that a checkpoint may stop: its value, or the first source, model or caller refusal.
pub(in crate::codec) type ModelFlow<Value, Admission, Domain, Visitor, Checkpoint = Infallible> =
    Result<ControlFlow<(), Value>, ModelSourceError<Admission, Domain, Visitor, Checkpoint>>;
