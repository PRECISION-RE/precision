use std::error::Error;

use precision_wire_model::{ScratchRefusal, SourceShapeError};
use thiserror::Error;

use crate::claims::error::IdentityTextError;

/// Scoped semantic projection failure after the Content declaration was validated.
#[derive(Debug, Error)]
pub enum ContentProjectionError {
    /// Original cumulative source-workspace refusal.
    #[error("claim content projection scratch refused")]
    Scratch(#[from] ScratchRefusal),
    /// Original projection protocol failure.
    #[error("claim content projection protocol failed")]
    Projection(#[from] precision_wire_model::ProjectionError),
    /// Original projection failure associated with a validated field.
    #[error("validated claim content field {field} projection failed")]
    FieldProjection {
        /// Original declaration field name.
        field: &'static str,
        /// Original projection protocol failure.
        #[source]
        source: precision_wire_model::ProjectionError,
    },
    /// Original refusal while preparing independent diagnostic backing.
    #[error("claim content diagnostic preparation failed")]
    DiagnosticPreparation(#[source] precision_wire_model::SourceDiagnosticPreparationError),
    /// A typed replay stop did not retain its original cause.
    #[error("claim content replay stopped without its original failure")]
    UnreportedTypedFailure,
    /// Original indexed field cause with independent diagnostic custody.
    #[error("validated claim content field {field} replay failed")]
    PreparedField {
        /// Original declaration field name.
        field: &'static str,
        /// Disposition recorded before the concrete error is erased.
        classification: precision_wire_model::SourceFailureClass,
        /// Original typed replay cause and its provider-owned custody.
        #[source]
        source: precision_wire_model::SourceDiagnosticCause,
    },
    /// Original text identity failure containing only fixed data.
    #[error("validated claim content field {field} replay failed")]
    IdentityText {
        /// Original declaration field name.
        field: &'static str,
        /// Exact decoding or projection failure from the original text traversal.
        #[source]
        source: IdentityTextError,
    },
    /// A required validated field disappeared during replay.
    #[error("validated claim content field {field} disappeared")]
    MissingField {
        /// Original declaration field name.
        field: &'static str,
    },
    /// A validated container or scalar changed shape during replay.
    #[error("validated claim content source shape changed")]
    Shape(#[from] SourceShapeError),
    /// A validated semantic discriminator changed during replay.
    #[error("validated claim content discriminator {field} changed ({decoded_bytes} bytes)")]
    Discriminator {
        /// Original discriminator name.
        field: &'static str,
        /// Complete decoded discriminator length.
        decoded_bytes: usize,
    },
    /// A replayed fixed-element count cannot represent its next element.
    #[error("validated claim content field {field} count {previous} overflows")]
    CountOverflow {
        /// Original declaration field name.
        field: &'static str,
        /// Number of preceding complete elements.
        previous: u64,
    },
    /// A sequence grew after its identity count was established.
    #[error(
        "validated claim content field {field} declares {declared} elements but emits at least {observed}"
    )]
    CountExceeded {
        /// Original declaration field name.
        field: &'static str,
        /// Complete count established before identity emission.
        declared: u64,
        /// Count at the first crossing.
        observed: u64,
    },
    /// A completed replay differs from its established identity count.
    #[error(
        "validated claim content field {field} declares {declared} elements but emits {actual}"
    )]
    CountMismatch {
        /// Original declaration field name.
        field: &'static str,
        /// Complete count established before identity emission.
        declared: u64,
        /// Complete observed replay count.
        actual: u64,
    },
}

impl ContentProjectionError {
    pub(crate) fn classified_prepared_field<Source, Traversal>(
        field: &'static str,
        source: Source,
        inspect: impl FnOnce(&Source) -> precision_wire_model::SourceFailureClass,
        preparation: precision_wire_model::SourceDiagnosticPreparation<Source, Traversal>,
    ) -> Self
    where
        Source: Error + Send + Sync + 'static,
        Traversal: Fn(
                &mut Source,
                &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
            ) -> Result<
                std::ops::ControlFlow<()>,
                precision_wire_model::SourceDiagnosticFinalizationError,
            > + Send
            + Sync
            + 'static,
    {
        let classification = inspect(&source);
        Self::PreparedField {
            field,
            classification,
            source: preparation.retain(source),
        }
    }

    pub(crate) fn classify(&self) -> precision_wire_model::SourceFailureClass {
        match self {
            Self::Scratch(_)
            | Self::Projection(_)
            | Self::FieldProjection { .. }
            | Self::DiagnosticPreparation(_)
            | Self::UnreportedTypedFailure => precision_wire_model::SourceFailureClass::Operational,
            Self::PreparedField { classification, .. } => *classification,
            Self::IdentityText { source, .. } => source.classify(),
            Self::MissingField { .. }
            | Self::Shape(_)
            | Self::Discriminator { .. }
            | Self::CountOverflow { .. }
            | Self::CountExceeded { .. }
            | Self::CountMismatch { .. } => precision_wire_model::SourceFailureClass::Unknown,
        }
    }

    pub(crate) fn visit_diagnostics(
        &mut self,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError>
    {
        match self {
            Self::PreparedField { source, .. } => source.visit_diagnostics(visitor),
            Self::Scratch(_)
            | Self::Projection(_)
            | Self::FieldProjection { .. }
            | Self::DiagnosticPreparation(_)
            | Self::UnreportedTypedFailure
            | Self::IdentityText { .. }
            | Self::MissingField { .. }
            | Self::Shape(_)
            | Self::Discriminator { .. }
            | Self::CountOverflow { .. }
            | Self::CountExceeded { .. }
            | Self::CountMismatch { .. } => Ok(std::ops::ControlFlow::Continue(())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn field_projection_preserves_field_and_original_protocol_cause() {
        let error = ContentProjectionError::FieldProjection {
            field: "value",
            source: precision_wire_model::ProjectionError::RepeatedRoot,
        };
        assert!(matches!(
            &error,
            ContentProjectionError::FieldProjection { field: "value", .. }
        ));
        assert_eq!(
            error.classify(),
            precision_wire_model::SourceFailureClass::Operational
        );
        assert_eq!(
            error
                .source()
                .and_then(|source| source.downcast_ref::<precision_wire_model::ProjectionError>()),
            Some(&precision_wire_model::ProjectionError::RepeatedRoot)
        );
    }
}
