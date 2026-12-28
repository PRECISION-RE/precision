use std::error::Error;

use thiserror::Error;

use crate::ProjectionError;

/// First typed failure of scoped source collection visitation.
#[derive(Debug, Error)]
pub enum CollectionSourceError<Element: Error + 'static> {
    /// Model validation failed for one element.
    #[error("source element {index} is invalid")]
    Element {
        /// Original zero-based occurrence.
        index: usize,
        /// Original model-owned failure.
        #[source]
        source: Element,
    },
    /// An element producer violated its root protocol.
    #[error("source element {index} violated its projection protocol")]
    Projection {
        /// Original zero-based occurrence.
        index: usize,
        /// Original root-protocol failure.
        #[source]
        source: ProjectionError,
    },
    /// The collection ignored a callback stop or stopped without one.
    #[error("invalid source collection protocol")]
    Producer(#[source] ProjectionError),
}

impl<Element: Error + 'static> CollectionSourceError<Element> {
    /// Visits managed diagnostics of the original indexed element failure.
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
            Self::Element { source, .. } => element(source, visitor),
            Self::Projection { .. } | Self::Producer(_) => Ok(std::ops::ControlFlow::Continue(())),
        }
    }

    /// Inspects the original element cause without changing its occurrence.
    pub fn classify(
        &self,
        element: impl FnOnce(&Element) -> crate::SourceFailureClass,
    ) -> crate::SourceFailureClass {
        match self {
            Self::Element { source, .. } => element(source),
            Self::Projection { .. } | Self::Producer(_) => crate::SourceFailureClass::Operational,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostic_traversal_keeps_the_original_encounter_index() {
        let mut error = CollectionSourceError::Element {
            index: 7,
            source: std::io::Error::from(std::io::ErrorKind::Interrupted),
        };
        let result = error.visit_diagnostics(
            |source, _| {
                assert_eq!(source.kind(), std::io::ErrorKind::Interrupted);
                Ok(std::ops::ControlFlow::Continue(()))
            },
            &mut |_| panic!("the element owns no diagnostic custody"),
        );
        assert!(matches!(result, Ok(std::ops::ControlFlow::Continue(()))));
        assert!(matches!(
            error,
            CollectionSourceError::Element { index: 7, .. }
        ));
    }
}
