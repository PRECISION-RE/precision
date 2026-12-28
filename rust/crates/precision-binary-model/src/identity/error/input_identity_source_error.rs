use super::InputIdentityParseError;
use precision_wire_model::SourceShapeError;
use thiserror::Error;

/// Borrowed identity parsing or decoded producer failure.
#[derive(Debug, Error)]
pub enum InputIdentitySourceError {
    /// Original source workspace refusal.
    #[error("input identity source workspace admission refused")]
    Scratch(#[from] precision_wire_model::ScratchRefusal),
    /// The identity requires decoded text.
    #[error("invalid input identity source representation")]
    Shape(#[from] SourceShapeError),
    /// Original identity length or hexadecimal predicate refusal.
    #[error("input identity source validation failed")]
    Parse(#[from] InputIdentityParseError),
    /// Producer exceeded its announced decoded byte length.
    #[error("identity character producer announced {announced} bytes and reached {attempted}")]
    DecodedLengthExceeded {
        /// Announced complete decoded UTF-8 length.
        announced: usize,
        /// First refused decoded-prefix byte length.
        attempted: usize,
    },
    /// Completed character production was shorter than announced.
    #[error("identity character producer announced {announced} bytes and completed {actual}")]
    DecodedLengthIncomplete {
        /// Announced complete decoded UTF-8 length.
        announced: usize,
        /// Actual completed decoded UTF-8 byte length.
        actual: usize,
    },
    /// Original UTF-8 refusal from decoded scalar storage.
    #[error("decoded input identity is not valid UTF-8")]
    DecodedUtf8(#[from] std::str::Utf8Error),
    /// Character production stopped without a local cause.
    #[error("identity character producer stopped unexpectedly")]
    ProducerStopped,
    /// Original scoped projection protocol failure.
    #[error("identity source projection refused")]
    Projection(#[from] precision_wire_model::ProjectionError),
    /// A claimed typed stop did not return its cause.
    #[error("identity source typed stop has no returned cause")]
    UnreportedTypedFailure,
}

impl InputIdentitySourceError {
    #[expect(
        clippy::unnecessary_wraps,
        reason = "the signature of the diagnostic visit of every source error"
    )]
    pub(crate) fn visit_diagnostics(
        &mut self,
        _: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError>
    {
        match self {
            Self::Scratch(_)
            | Self::Shape(_)
            | Self::Parse(_)
            | Self::DecodedLengthExceeded { .. }
            | Self::DecodedLengthIncomplete { .. }
            | Self::DecodedUtf8(_)
            | Self::ProducerStopped
            | Self::Projection(_)
            | Self::UnreportedTypedFailure => Ok(std::ops::ControlFlow::Continue(())),
        }
    }

    pub(crate) fn classify(&self) -> precision_wire_model::SourceFailureClass {
        use precision_wire_model::SourceFailureClass;
        match self {
            Self::Shape(_) | Self::Parse(_) => SourceFailureClass::SemanticRejection,
            Self::Scratch(_)
            | Self::DecodedLengthExceeded { .. }
            | Self::DecodedLengthIncomplete { .. }
            | Self::ProducerStopped
            | Self::Projection(_)
            | Self::UnreportedTypedFailure => SourceFailureClass::Operational,
            Self::DecodedUtf8(_) => SourceFailureClass::Unknown,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::InputIdentitySourceError;
    use std::error::Error;

    #[test]
    fn decoded_utf8_refusal_keeps_the_original_walkable_source() {
        let original = String::from_utf8(vec![0xff]).unwrap_err().utf8_error();
        let error = InputIdentitySourceError::from(original);
        let source = error
            .source()
            .unwrap()
            .downcast_ref::<std::str::Utf8Error>()
            .unwrap();
        assert_eq!(*source, original);
        assert_eq!(source.valid_up_to(), 0);
        assert_eq!(source.error_len(), Some(1));
        assert!(matches!(error, InputIdentitySourceError::DecodedUtf8(_)));
    }
}
