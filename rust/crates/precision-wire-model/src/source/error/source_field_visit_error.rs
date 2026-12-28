use std::error::Error;

use super::{CollectionSourceError, SourceShapeError};

/// Structural or original occurrence failure while replaying one declared source field.
#[derive(Debug, thiserror::Error)]
pub enum SourceFieldVisitError<E: Error + 'static> {
    /// A declared field requires an object or positional sequence.
    #[error("source field replay requires a struct representation")]
    Shape(#[source] SourceShapeError),
    /// Original indexed field consumer or source protocol failure.
    #[error("source field occurrence replay failed")]
    Occurrences(#[source] CollectionSourceError<E>),
}

impl<E: Error + 'static> SourceFieldVisitError<E> {
    /// Visits managed diagnostics of the original indexed field failure.
    ///
    /// # Errors
    /// Original diagnostic ownership or visitor refusal.
    pub fn visit_diagnostics(
        &mut self,
        element: impl FnOnce(
            &mut E,
            &mut crate::SourceDiagnosticVisitor<'_>,
        ) -> Result<
            std::ops::ControlFlow<()>,
            crate::SourceDiagnosticFinalizationError,
        >,
        visitor: &mut crate::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, crate::SourceDiagnosticFinalizationError> {
        match self {
            Self::Shape(_) => Ok(std::ops::ControlFlow::Continue(())),
            Self::Occurrences(source) => source.visit_diagnostics(element, visitor),
        }
    }
}
