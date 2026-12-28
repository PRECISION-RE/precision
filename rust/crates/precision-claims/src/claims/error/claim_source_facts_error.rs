use std::error::Error;

use precision_wire_model::{ModelProjectionError, SourceModel};
use thiserror::Error;

use crate::Claim;
use crate::claims::source::ContentProjectionError;

/// Original model, fixed-field or caller refusal of a stored-claim facts projection.
#[derive(Debug, Error)]
pub enum ClaimSourceFactsError<Visitor: Error + 'static> {
    /// Complete claim declaration, typed identity or model-delivery refusal.
    #[error("stored claim validation refused")]
    Model(#[source] ModelProjectionError<<Claim as SourceModel>::Error>),
    /// Original fixed-field source or cumulative resource refusal.
    #[error("stored claim facts refused")]
    Fields(#[from] ContentProjectionError),
    /// Original consumer refusal after complete validation.
    #[error("stored claim facts consumer refused")]
    Visitor(#[source] Visitor),
}

impl<Visitor: Error + 'static> ClaimSourceFactsError<Visitor> {
    /// Visits every managed diagnostic in the original model or caller failure.
    ///
    /// # Errors
    /// Original diagnostic ownership or visitor refusal.
    pub fn visit_diagnostics(
        &mut self,
        caller: impl FnOnce(
            &mut Visitor,
            &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
        ) -> Result<
            std::ops::ControlFlow<()>,
            precision_wire_model::SourceDiagnosticFinalizationError,
        >,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError>
    {
        match self {
            Self::Model(source) => {
                source.visit_diagnostics(Claim::visit_source_failure_diagnostics, visitor)
            }
            Self::Fields(source) => source.visit_diagnostics(visitor),
            Self::Visitor(source) => caller(source, visitor),
        }
    }

    /// Inspects the original failure without deciding persisted damage.
    pub fn classify(&self) -> precision_wire_model::SourceFailureClass {
        match self {
            Self::Model(source) => source.classify(Claim::classify_source_failure),
            Self::Fields(source) => match source.classify() {
                precision_wire_model::SourceFailureClass::Operational => {
                    precision_wire_model::SourceFailureClass::Operational
                }
                precision_wire_model::SourceFailureClass::SemanticRejection
                | precision_wire_model::SourceFailureClass::Unknown => {
                    precision_wire_model::SourceFailureClass::Unknown
                }
            },
            Self::Visitor(_) => precision_wire_model::SourceFailureClass::Unknown,
        }
    }
}
