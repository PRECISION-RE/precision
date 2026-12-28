use std::error::Error;
use thiserror::Error;

use super::ModelProjectionError;

/// First checked model failure or original caller cause.
#[derive(Debug, Error)]
pub enum ModelVisitError<D: Error + 'static, V: Error + 'static> {
    /// Original model, acquisition or projection failure.
    #[error("model projection refused")]
    Model(#[from] ModelProjectionError<D>),
    /// Original caller failure preceding any common projection fault.
    #[error("model consumer refused")]
    Visitor {
        /// Original caller error.
        #[source]
        source: V,
    },
}

impl<D: Error + 'static, V: Error + 'static> ModelVisitError<D, V> {
    /// Visits diagnostics of the original model or consumer failure.
    ///
    /// # Errors
    /// Original diagnostic ownership or visitor refusal.
    pub fn visit_diagnostics(
        &mut self,
        domain: impl FnOnce(
            &mut D,
            &mut crate::SourceDiagnosticVisitor<'_>,
        ) -> Result<
            std::ops::ControlFlow<()>,
            crate::SourceDiagnosticFinalizationError,
        >,
        consumer: impl FnOnce(
            &mut V,
            &mut crate::SourceDiagnosticVisitor<'_>,
        ) -> Result<
            std::ops::ControlFlow<()>,
            crate::SourceDiagnosticFinalizationError,
        >,
        visitor: &mut crate::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, crate::SourceDiagnosticFinalizationError> {
        match self {
            Self::Model(source) => source.visit_diagnostics(domain, visitor),
            Self::Visitor { source } => consumer(source, visitor),
        }
    }
}
