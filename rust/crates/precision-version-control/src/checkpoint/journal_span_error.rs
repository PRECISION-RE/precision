use thiserror::Error;

/// Rejection of a text that is not a journal span written `first-last`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("a journal span is two decimal numbers without sign or leading zeros joined by a dash")]
pub struct JournalSpanError;
