use thiserror::Error;

use crate::SourceShape;

/// A source node has the wrong model representation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum SourceShapeError {
    /// Actual and required structural kinds.
    #[error("expected {expected:?}, found {found:?}")]
    Mismatch {
        /// Required model representation.
        expected: SourceShape,
        /// Actual source representation.
        found: SourceShape,
    },
    /// The model accepts several structural representations.
    #[error("expected one of {expected:?}, found {found:?}")]
    MismatchChoices {
        /// Complete accepted representation set.
        expected: &'static [SourceShape],
        /// Actual source representation.
        found: SourceShape,
    },
}
