use std::error::Error;

use thiserror::Error;

use super::super::CanonicalSequenceError;
use super::{CollectionSourceError, SequenceModelError, SourceShapeError};

/// Original schema, element, scratch or order failure of a borrowed ordered-set model.
#[derive(Debug, Error)]
pub enum OrderedSetModelError<Element: Error + 'static> {
    /// The model requires an array source.
    #[error("invalid ordered set source representation")]
    Shape(#[from] SourceShapeError),
    /// First original element failure while the elements were checked for their order.
    #[error("invalid ordered set source element")]
    Elements(#[from] CollectionSourceError<Element>),
    /// The elements are not strictly increasing, so the spelling is not the one set the canonical form writes.
    #[error("ordered set elements are out of canonical order")]
    NotCanonical(#[from] CanonicalSequenceError),
    /// The elements failed as a sequence while they were projected.
    #[error("invalid ordered set source projection")]
    Projection(#[from] SequenceModelError<Element>),
}

impl<Element: Error + 'static> OrderedSetModelError<Element> {
    /// Visits diagnostics of the original set element failure.
    ///
    /// # Errors
    /// Original diagnostic ownership or visitor refusal.
    pub fn visit_diagnostics(
        &mut self,
        element: impl FnOnce(
            &mut Element,
            &mut crate::SourceDiagnosticVisitor<'_>,
        ) -> Result<
            std::ops::ControlFlow<()>,
            crate::SourceDiagnosticFinalizationError,
        >,
        visitor: &mut crate::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, crate::SourceDiagnosticFinalizationError> {
        match self {
            Self::Shape(_) | Self::NotCanonical(_) => Ok(std::ops::ControlFlow::Continue(())),
            Self::Elements(source) => source.visit_diagnostics(element, visitor),
            Self::Projection(source) => source.visit_diagnostics(element, visitor),
        }
    }

    /// Inspects the original set element failure without changing its occurrence.
    pub fn classify(
        &self,
        element: impl FnOnce(&Element) -> crate::SourceFailureClass,
    ) -> crate::SourceFailureClass {
        match self {
            Self::Shape(_) | Self::NotCanonical(_) => crate::SourceFailureClass::SemanticRejection,
            Self::Elements(source) => source.classify(element),
            Self::Projection(source) => source.classify(element),
        }
    }
}
