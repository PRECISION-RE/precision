use std::num::TryFromIntError;

use precision_wire_model::{ProjectionError, ScratchRefusal};
use thiserror::Error;

/// Refusal while replaying a validated integer's typed identity bytes.
#[derive(Debug, Error)]
pub(super) enum IntegerIdentityError {
    #[error("integer identity workspace refused")]
    Scratch(#[from] ScratchRefusal),
    #[error("integer identity element is not an unsigned byte")]
    NonUnsignedByte,
    #[error("integer identity byte {value} exceeds its numeric range")]
    ByteRange {
        value: u64,
        #[source]
        source: TryFromIntError,
    },
    #[error("integer identity byte count {previous} overflows")]
    LengthOverflow { previous: u64 },
    #[error("integer identity declares {declared} bytes but emits at least {observed}")]
    LengthExceeded { declared: u64, observed: u64 },
    #[error("integer identity declares {declared} bytes but emits {actual}")]
    LengthMismatch { declared: u64, actual: u64 },
    #[error("integer identity byte traversal failed")]
    Projection(#[from] ProjectionError),
}

impl IntegerIdentityError {
    #[expect(
        clippy::unnecessary_wraps,
        reason = "the signature of the diagnostic visit of every source error"
    )]
    pub(super) fn visit_diagnostics(
        &mut self,
        _: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError>
    {
        match self {
            Self::Scratch(_)
            | Self::NonUnsignedByte
            | Self::ByteRange { .. }
            | Self::LengthOverflow { .. }
            | Self::LengthExceeded { .. }
            | Self::LengthMismatch { .. }
            | Self::Projection(_) => Ok(std::ops::ControlFlow::Continue(())),
        }
    }
}
