use precision_claims::NamespaceId;

use crate::DerivedError;

/// Compares one stored figure with its independently walked measure.
///
/// Opaque claims omit their element-index bytes, making the byte sum a lower bound.
/// Stored-value memory remains exact for every borrowed item.
/// Recorded figures never size traversal storage.
///
/// # Errors
/// A false byte total or retained-memory claim.
pub(super) fn check_stored_measure(
    namespace: NamespaceId,
    measure: &'static str,
    recorded: u64,
    walked: u64,
    exact: bool,
) -> Result<(), DerivedError> {
    if walked > recorded || (exact && walked != recorded) {
        return Err(DerivedError::NamespaceMeasureMismatch {
            namespace,
            measure,
            recorded,
            walked,
        });
    }
    Ok(())
}
