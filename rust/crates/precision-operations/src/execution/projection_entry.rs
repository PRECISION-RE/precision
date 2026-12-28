use std::ops::ControlFlow;

use crate::OperationError;

/// Preserves the first projection fault or typed stop before an operation begins.
pub(crate) fn projection_entry() -> Result<ControlFlow<()>, OperationError> {
    precision_wire_model::projection_checkpoint()
        .map_err(precision_journal::DerivedError::from)
        .map_err(precision_journal::JournalError::from)
        .map_err(OperationError::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn earlier_typed_stop_remains_with_its_original_owner() {
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            assert!(projection_entry().unwrap().is_break());
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }
}
