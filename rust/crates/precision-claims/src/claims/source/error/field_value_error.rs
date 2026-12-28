use std::error::Error;

use thiserror::Error;

/// One validated field refused during occurrence replay.
#[derive(Debug, Error)]
pub(in crate::claims::source) enum FieldValueError<E: Error + 'static> {
    /// Original typed model or occurrence refusal.
    #[error("validated field value replay failed")]
    Value {
        /// Original typed field failure.
        #[source]
        source: E,
        /// The concrete field owner's diagnostic traversal.
        traversal: precision_wire_model::SourceDiagnosticTraversal<E>,
    },
    /// A unique declaration field repeated during replay.
    #[error("validated field repeated during replay")]
    Repeated,
}

impl<E: Error + 'static> FieldValueError<E> {
    pub(in crate::claims::source) fn visit_diagnostics(
        &mut self,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError>
    {
        match self {
            Self::Value { source, traversal } => traversal(source, visitor),
            Self::Repeated => Ok(std::ops::ControlFlow::Continue(())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn traversal_keeps_the_original_field_failure_and_stop() {
        #[expect(
            clippy::unnecessary_wraps,
            reason = "the signature of a diagnostic traversal"
        )]
        fn visit(
            source: &mut std::io::Error,
            _: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
        ) -> Result<
            std::ops::ControlFlow<()>,
            precision_wire_model::SourceDiagnosticFinalizationError,
        > {
            assert_eq!(source.kind(), std::io::ErrorKind::Interrupted);
            Ok(std::ops::ControlFlow::Break(()))
        }
        let mut error = FieldValueError::Value {
            source: std::io::Error::from(std::io::ErrorKind::Interrupted),
            traversal: visit,
        };
        let result =
            error.visit_diagnostics(&mut |_| panic!("the field has no diagnostic custody"));
        assert!(matches!(result, Ok(std::ops::ControlFlow::Break(()))));
        assert!(
            matches!(error, FieldValueError::Value { source, .. } if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }
}
