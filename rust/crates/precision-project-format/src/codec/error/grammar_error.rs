use thiserror::Error;

use crate::codec::{Expectation, SourceKind};

/// First impossible grammatical prefix in a borrowed JSON source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error, bon::Builder)]
#[error("expected {expected:?} at byte {offset}, found {found:?}")]
pub struct GrammarError {
    /// Byte where the prefix becomes impossible, or EOF for incomplete input.
    pub offset: usize,
    /// Required grammatical role.
    pub expected: Expectation,
    /// Actual lexical category without retaining token contents.
    pub found: SourceKind,
}
