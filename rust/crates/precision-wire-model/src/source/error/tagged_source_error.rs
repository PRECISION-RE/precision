use std::error::Error;
use thiserror::Error;

use crate::{BufferedSourceError, ProjectionError, SourceShapeError};

/// Input-ordered tag conversion and complete ordinary-content acquisition failures.
#[derive(Debug, Error)]
pub enum TaggedSourceError<E: Error + 'static> {
    /// Original tag decoder refusal.
    #[error("tag conversion refused")]
    Tag {
        /// Original tag conversion cause.
        #[source]
        source: E,
    },
    /// Required tag was absent after ordinary acquisition completed.
    #[error("missing tag {name}")]
    Missing {
        /// Declared tag member name.
        name: &'static str,
    },
    /// A second tag was encountered before its value was consumed.
    #[error("duplicate tag {name}")]
    Duplicate {
        /// Repeated declared tag member name.
        name: &'static str,
    },
    /// Original acquisition or capability failure.
    #[error("tagged source acquisition refused")]
    Acquisition {
        /// Original source acquisition cause.
        #[source]
        source: BufferedSourceError,
    },
    /// Original common projection fault.
    #[error("invalid tagged source producer")]
    Projection {
        /// Original checked projection cause.
        #[source]
        source: ProjectionError,
    },
    /// A typed stop was claimed without its operation failure.
    #[error("tagged source stopped without its typed failure")]
    UnreportedTypedFailure,
    /// Root was neither an object nor a sequence.
    #[error("invalid tagged source shape")]
    Shape(#[from] SourceShapeError),
}

impl<E: Error + 'static> TaggedSourceError<E> {
    /// Visits diagnostic custody owned by the original tag conversion failure.
    ///
    /// # Errors
    /// Original diagnostic visitor refusal.
    pub fn visit_diagnostics(
        &mut self,
        tag: impl FnOnce(
            &mut E,
            &mut crate::SourceDiagnosticVisitor<'_>,
        )
            -> Result<std::ops::ControlFlow<()>, crate::SourceDiagnosticFinalizationError>,
        visitor: &mut crate::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, crate::SourceDiagnosticFinalizationError> {
        match self {
            Self::Tag { source } => tag(source, visitor),
            Self::Acquisition { source } => source.visit_diagnostics(visitor),
            Self::Missing { .. }
            | Self::Duplicate { .. }
            | Self::Projection { .. }
            | Self::UnreportedTypedFailure
            | Self::Shape(_) => Ok(std::ops::ControlFlow::Continue(())),
        }
    }
}

impl<E: Error + 'static> From<crate::ProjectionVisitError<Self>> for TaggedSourceError<E> {
    fn from(error: crate::ProjectionVisitError<Self>) -> Self {
        match error {
            crate::ProjectionVisitError::Projection { source } => Self::Projection { source },
            crate::ProjectionVisitError::Visitor { source } => source,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, ops::ControlFlow};

    #[derive(Debug, Error)]
    #[error("tag refused")]
    struct TagRefusal;

    #[test]
    fn tag_diagnostic_traversal_preserves_the_original_cause_and_stop() {
        let mut failure = TaggedSourceError::Tag { source: TagRefusal };
        let called = Cell::new(false);
        let mut visitor = |_| panic!("tag fixture owns no custody");
        let outcome = failure
            .visit_diagnostics(
                |_, _| {
                    called.set(true);
                    Ok(ControlFlow::Break(()))
                },
                &mut visitor,
            )
            .unwrap();
        assert!(called.get());
        assert!(outcome.is_break());
        assert!(matches!(
            failure,
            TaggedSourceError::Tag { source: TagRefusal }
        ));
    }
}
