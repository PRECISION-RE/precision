use std::num::ParseIntError;

use thiserror::Error;

use super::SourceShapeError;

/// Scalar model conversion without ownership of the rejected spelling.
#[derive(Debug, Error)]
pub enum ScalarSourceError {
    /// Wrong structural source kind.
    #[error("invalid scalar source representation")]
    Shape(#[from] SourceShapeError),
    /// Ordinary integer decoding classifies negative zero as floating point.
    #[error("floating negative zero is not an integer of type {target}")]
    NegativeZero {
        /// Static Rust scalar type name.
        target: &'static str,
    },
    /// Original machine-integer conversion failure.
    #[error("source number is not representable as {target}")]
    Integer {
        /// Static Rust scalar type name.
        target: &'static str,
        /// Original exact parsing cause.
        #[source]
        source: ParseIntError,
    },
    /// Checked numeric conversion failure with original source provenance.
    #[error("checked integer conversion refused")]
    CheckedInteger(#[from] super::CheckedIntegerError),
    /// Generic `FromStr` conversion cannot consume a segmented numeric source.
    #[error("segmented source number requires a supported primitive conversion for {target}")]
    CheckedNumberRequiresPrimitive {
        /// Static Rust scalar type name.
        target: &'static str,
    },
    /// The inherited buffered operation cannot perform this scalar conversion.
    #[error("buffered scalar source operation refused")]
    BufferedOperation(#[from] crate::BufferedOperationError),
    /// The checked numeric producer stopped without an enclosing typed failure.
    #[error("numeric source stopped without a caller stop")]
    NumberStopped,
    /// The original scoped producer protocol failure.
    #[error("numeric source projection refused")]
    Projection(#[from] crate::ProjectionError),
    /// Original source account refused the scalar workspace.
    #[error("scalar source workspace admission refused")]
    Scratch(#[from] crate::ScratchRefusal),
    /// A numeric conversion claimed a typed stop without returning its cause.
    #[error("numeric conversion typed stop has no returned cause")]
    UnreportedTypedFailure,
}

impl ScalarSourceError {
    #[expect(
        clippy::unnecessary_wraps,
        reason = "the signature of the diagnostic visit of every source error"
    )]
    pub(crate) fn visit_diagnostics(
        &mut self,
        _: &mut crate::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, crate::SourceDiagnosticFinalizationError> {
        match self {
            Self::Shape(_)
            | Self::NegativeZero { .. }
            | Self::Integer { .. }
            | Self::CheckedInteger(_)
            | Self::CheckedNumberRequiresPrimitive { .. }
            | Self::BufferedOperation(_)
            | Self::NumberStopped
            | Self::Projection(_)
            | Self::Scratch(_)
            | Self::UnreportedTypedFailure => Ok(std::ops::ControlFlow::Continue(())),
        }
    }

    pub(crate) fn classify(&self) -> crate::SourceFailureClass {
        match self {
            Self::Shape(_)
            | Self::NegativeZero { .. }
            | Self::Integer { .. }
            | Self::CheckedInteger(
                super::CheckedIntegerError::Empty { .. }
                | super::CheckedIntegerError::InvalidDigit { .. }
                | super::CheckedIntegerError::NegativeUnsigned { .. }
                | super::CheckedIntegerError::Overflow { .. },
            ) => crate::SourceFailureClass::SemanticRejection,
            Self::CheckedInteger(super::CheckedIntegerError::IndexOverflow { .. })
            | Self::CheckedNumberRequiresPrimitive { .. }
            | Self::BufferedOperation(_)
            | Self::NumberStopped
            | Self::Projection(_)
            | Self::Scratch(_)
            | Self::UnreportedTypedFailure => crate::SourceFailureClass::Operational,
        }
    }
}
