use precision_wire_model::SourceShapeError;
use std::num::ParseIntError;
use thiserror::Error;

/// Borrowed decimal conversion without retaining rejected text.
#[derive(Debug, Error)]
pub enum DecimalSourceError {
    /// Original source workspace refusal.
    #[error("decimal source workspace admission refused")]
    Scratch(#[from] precision_wire_model::ScratchRefusal),
    /// The decimal adapter requires a decoded string.
    #[error("invalid decimal source representation")]
    Shape(#[from] SourceShapeError),
    /// Original primitive parser refusal.
    #[error("decimal source is not representable as {target}")]
    Integer {
        /// Static primitive type name.
        target: &'static str,
        /// Original standard integer parsing cause.
        #[source]
        source: ParseIntError,
    },
    /// Scalar-sized prefix storage could not retain the next character.
    #[error("decimal prefix requires {required_bytes} bytes, capacity is {capacity_bytes}")]
    PrefixCapacity {
        /// Complete immediate prefix requirement.
        required_bytes: usize,
        /// Fixed scalar-width storage capacity.
        capacity_bytes: usize,
        /// Original fixed-capacity string refusal with its bounded character.
        #[source]
        source: arrayvec::CapacityError<char>,
    },
    /// Parseable text differs from canonical decimal formatting.
    #[error("decimal source with {decoded_bytes} decoded bytes is not canonical")]
    NotCanonical {
        /// Complete decoded UTF-8 length.
        decoded_bytes: usize,
    },
    /// The character producer stopped before conversion completed.
    #[error("decimal character producer stopped unexpectedly")]
    ProducerStopped,
    /// Original scoped projection protocol failure.
    #[error("decimal source projection refused")]
    Projection(#[from] precision_wire_model::ProjectionError),
    /// A claimed typed stop did not return its cause.
    #[error("decimal source typed stop has no returned cause")]
    UnreportedTypedFailure,
}

impl DecimalSourceError {
    /// Visits the managed diagnostics of this concrete decimal failure.
    ///
    /// # Errors
    /// Original diagnostic visitor refusal.
    pub fn visit_diagnostics(
        &mut self,
        _: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError>
    {
        match self {
            Self::Scratch(_)
            | Self::Shape(_)
            | Self::Integer { .. }
            | Self::PrefixCapacity { .. }
            | Self::NotCanonical { .. }
            | Self::ProducerStopped
            | Self::Projection(_)
            | Self::UnreportedTypedFailure => Ok(std::ops::ControlFlow::Continue(())),
        }
    }

    /// Inspects the original decimal failure without consuming its cause.
    pub fn classify(&self) -> precision_wire_model::SourceFailureClass {
        use precision_wire_model::SourceFailureClass;

        match self {
            Self::Shape(_) | Self::Integer { .. } | Self::NotCanonical { .. } => {
                SourceFailureClass::SemanticRejection
            }
            Self::Scratch(_)
            | Self::ProducerStopped
            | Self::Projection(_)
            | Self::UnreportedTypedFailure => SourceFailureClass::Operational,
            Self::PrefixCapacity { .. } => SourceFailureClass::Unknown,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::DecimalSourceError;
    use arrayvec::ArrayString;
    use std::error::Error;

    #[test]
    fn classification_preserves_semantic_and_protocol_refusals() {
        use precision_wire_model::{ProjectionError, SourceFailureClass};

        let semantic = DecimalSourceError::NotCanonical { decoded_bytes: 3 };
        let protocol = DecimalSourceError::Projection(ProjectionError::ZeroRoot);
        assert_eq!(semantic.classify(), SourceFailureClass::SemanticRejection);
        assert_eq!(protocol.classify(), SourceFailureClass::Operational);
        assert!(matches!(
            semantic,
            DecimalSourceError::NotCanonical { decoded_bytes: 3 }
        ));
    }

    #[test]
    fn prefix_capacity_keeps_the_original_bounded_character_and_source() {
        let mut prefix = ArrayString::<1>::new_const();
        let refused = prefix.try_push('é').unwrap_err();
        let error = DecimalSourceError::PrefixCapacity {
            required_bytes: 'é'.len_utf8(),
            capacity_bytes: prefix.capacity(),
            source: refused,
        };
        assert_eq!(
            error.classify(),
            precision_wire_model::SourceFailureClass::Unknown
        );
        let source = error
            .source()
            .unwrap()
            .downcast_ref::<arrayvec::CapacityError<char>>()
            .unwrap();
        assert_eq!(source.element(), 'é');
        assert!(matches!(
            error,
            DecimalSourceError::PrefixCapacity {
                required_bytes: 2,
                capacity_bytes: 1,
                ..
            }
        ));
        assert!(prefix.is_empty());
    }
}
