use thiserror::Error;

/// A pass observed that its call was cancelled, before the call changed anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("the call was cancelled before it changed the project")]
pub struct CallCancelled;
