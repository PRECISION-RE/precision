use precision_claims::{NamespaceId, ReadCertificate};
use precision_resource_bounds::ResourceBounds;
use precision_store::StoreRead;
use std::ops::ControlFlow;

use crate::JournalError;

/// Whether the actual confirmed source retains exactly the candidate's reads.
///
/// Every original ordinal and canonical row is validated, including rows after an inequality.
/// A short or long stored partition refuses rather than becoming an unequal certificate.
/// `None` preserves explicit confirmed-baseline unavailability.
///
/// # Errors
///
/// Original confirmed-role, canonical row, ordinal/count, resource or backend refusal.
pub(crate) fn stored_reads_equal(
    reader: &impl StoreRead,
    namespace: NamespaceId,
    reads: &ReadCertificate,
    bounds: &ResourceBounds,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), Option<bool>>, JournalError> {
    super::storage::confirmed_reads_equal(reader, namespace, reads, bounds, checkpoint)
}
