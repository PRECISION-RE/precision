use super::{CollectionSourceError, SourceShapeError};
use crate::ScratchRefusal;
use std::error::Error;
use thiserror::Error;

/// Named model admission, shape, member validation or declaration failure.
#[derive(Debug, Error)]
pub enum ObjectModelError<Field: Error + 'static> {
    /// Original account refused the live borrowed view.
    #[error("object model view admission refused")]
    Scratch(#[from] ScratchRefusal),
    /// Original projection protocol failure before member validation.
    #[error("object model projection failed")]
    Projection(#[from] crate::ProjectionError),
    /// A claimed model failure had no retained cause.
    #[error("object model stopped without its claimed failure")]
    UnreportedTypedFailure,
    /// Invalid outer representation.
    #[error("invalid object model source shape")]
    Shape(#[from] SourceShapeError),
    /// Original ordered member or producer failure.
    #[error("object model member validation failed")]
    Members(#[from] CollectionSourceError<Field>),
    /// Missing declared field or deferred projection failure.
    #[error("object model declaration failed")]
    Declaration {
        /// Original typed declaration cause.
        #[source]
        source: Field,
    },
}

impl<Field: Error + 'static> ObjectModelError<Field> {
    /// Transfers the model-owned cause while preserving the original occurrence and protocol failure.
    #[doc(hidden)]
    #[must_use]
    pub fn map_field<Output: Error + 'static>(
        self,
        map: impl FnOnce(Field) -> Output,
    ) -> ObjectModelError<Output> {
        match self {
            Self::Scratch(source) => ObjectModelError::Scratch(source),
            Self::Projection(source) => ObjectModelError::Projection(source),
            Self::UnreportedTypedFailure => ObjectModelError::UnreportedTypedFailure,
            Self::Shape(source) => ObjectModelError::Shape(source),
            Self::Members(source) => ObjectModelError::Members(match source {
                CollectionSourceError::Element { index, source } => {
                    CollectionSourceError::Element {
                        index,
                        source: map(source),
                    }
                }
                CollectionSourceError::Projection { index, source } => {
                    CollectionSourceError::Projection { index, source }
                }
                CollectionSourceError::Producer(source) => CollectionSourceError::Producer(source),
            }),
            Self::Declaration { source } => ObjectModelError::Declaration {
                source: map(source),
            },
        }
    }

    /// Visits managed diagnostics of the original declaration or indexed member failure.
    ///
    /// # Errors
    /// Original diagnostic ownership or visitor refusal.
    pub fn visit_diagnostics(
        &mut self,
        field: impl FnOnce(
            &mut Field,
            &mut crate::SourceDiagnosticVisitor<'_>,
        ) -> Result<
            std::ops::ControlFlow<()>,
            crate::SourceDiagnosticFinalizationError,
        >,
        visitor: &mut crate::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, crate::SourceDiagnosticFinalizationError> {
        match self {
            Self::Members(source) => source.visit_diagnostics(field, visitor),
            Self::Declaration { source } => field(source, visitor),
            Self::Scratch(_)
            | Self::Projection(_)
            | Self::UnreportedTypedFailure
            | Self::Shape(_) => Ok(std::ops::ControlFlow::Continue(())),
        }
    }

    /// Inspects the declaration cause while retaining its source wrapper.
    pub fn classify(
        &self,
        field: impl FnOnce(&Field) -> crate::SourceFailureClass,
    ) -> crate::SourceFailureClass {
        match self {
            Self::Shape(_) => crate::SourceFailureClass::SemanticRejection,
            Self::Members(source) => source.classify(field),
            Self::Declaration { source } => field(source),
            Self::Scratch(_) | Self::Projection(_) | Self::UnreportedTypedFailure => {
                crate::SourceFailureClass::Operational
            }
        }
    }
}
