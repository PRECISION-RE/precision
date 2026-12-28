use std::error::Error;

use thiserror::Error;

use super::{CollectionSourceError, ModelProjectionError, SourceShapeError};
use crate::ScratchRefusal;

/// Original schema, element or scratch failure of a borrowed sequence model.
#[derive(Debug, Error)]
pub enum SequenceModelError<Element: Error + 'static> {
    /// Original projection protocol failure.
    #[error("sequence source projection failed")]
    Projection(#[from] crate::ProjectionError),
    /// A claimed typed stop did not return its original cause.
    #[error("sequence source typed stop has no returned cause")]
    UnreportedTypedFailure,
    /// The model requires an array source.
    #[error("invalid sequence source representation")]
    Shape(#[from] SourceShapeError),
    /// First original element failure or producer violation.
    #[error("invalid sequence source element")]
    Elements(#[from] CollectionSourceError<ModelProjectionError<Element>>),
    /// The pass refused the scratch that retaining the constructed elements needs.
    #[error("invalid sequence source scratch")]
    Scratch(#[from] ScratchRefusal),
    /// The allocator refused the already admitted sequence backing.
    #[error("sequence source backing allocation failed")]
    Allocation(#[source] std::collections::TryReserveError),
    /// The receiving scope could not retain the original sequence capacity.
    #[error("sequence construction capacity transfer failed")]
    ConstructionCapacity(#[from] crate::ConstructionCapacityError),
}

impl<Element: Error + 'static> SequenceModelError<Element> {
    /// Visits diagnostics owned by the original indexed element failure.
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
            Self::Elements(source) => source.visit_diagnostics(
                |source, visitor| source.visit_diagnostics(element, visitor),
                visitor,
            ),
            Self::Projection(_)
            | Self::UnreportedTypedFailure
            | Self::Shape(_)
            | Self::Scratch(_)
            | Self::Allocation(_)
            | Self::ConstructionCapacity(_) => Ok(std::ops::ControlFlow::Continue(())),
        }
    }

    /// Inspects the model failure while preserving the original indexed cause.
    pub fn classify(
        &self,
        element: impl FnOnce(&Element) -> crate::SourceFailureClass,
    ) -> crate::SourceFailureClass {
        match self {
            Self::Shape(_) => crate::SourceFailureClass::SemanticRejection,
            Self::Elements(source) => source.classify(|source| source.classify(element)),
            Self::Projection(_)
            | Self::UnreportedTypedFailure
            | Self::Scratch(_)
            | Self::Allocation(_)
            | Self::ConstructionCapacity(_) => crate::SourceFailureClass::Operational,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn traversal_reaches_the_original_indexed_domain_failure() {
        let mut error = SequenceModelError::Elements(CollectionSourceError::Element {
            index: 3,
            source: ModelProjectionError::Domain {
                source: std::io::Error::from(std::io::ErrorKind::Interrupted),
            },
        });
        let mut called = false;
        let result = error.visit_diagnostics(
            |source, _| {
                called = true;
                assert_eq!(source.kind(), std::io::ErrorKind::Interrupted);
                Ok(std::ops::ControlFlow::Continue(()))
            },
            &mut |_| panic!("the domain has no diagnostic custody"),
        );
        assert!(matches!(result, Ok(std::ops::ControlFlow::Continue(()))));
        assert!(called);
        assert!(matches!(
            error,
            SequenceModelError::Elements(CollectionSourceError::Element { index: 3, .. })
        ));
    }
}
