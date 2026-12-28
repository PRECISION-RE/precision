use precision_claims::NamespaceId;

use crate::{DerivedError, JournalError};

/// Requires an exact fixed-width big-endian ordinal suffix.
///
/// # Errors
/// The suffix differs in length or value from the expected ordinal.
pub(super) fn require_ordinal_suffix(
    namespace: NamespaceId,
    suffix: &[u8],
    expected: u64,
) -> Result<(), JournalError> {
    if suffix == expected.to_be_bytes() {
        Ok(())
    } else {
        Err(DerivedError::RowKeyMismatch { namespace }.into())
    }
}
