use std::ops::ControlFlow;

use precision_claims::{NamespaceId, ReadCertificate};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_store::StoreRead;

use super::resolve::read_production_facts;
use crate::derived::storage::generation::tables_of;
use crate::{JournalError, NamespaceSource};

/// Compares candidate reads with the actual independently retained confirmed source.
///
/// `None` reports an unavailable baseline, never an empty certificate.
pub(crate) fn confirmed_reads_equal(
    reader: &impl StoreRead,
    namespace: NamespaceId,
    reads: &ReadCertificate,
    bounds: &ResourceBounds,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), Option<bool>>, JournalError> {
    checkpoint()?;
    let memory = ScopedMemory::new(bounds);
    let tables = tables_of(reader, namespace)?;
    let ControlFlow::Continue(source) = read_production_facts(
        reader,
        &tables,
        namespace,
        NamespaceSource::Confirmed,
        &memory,
    )?
    else {
        return Ok(ControlFlow::Break(()));
    };
    checkpoint()?;
    match source {
        Some(source) => source
            .reads_equal(reader, reads, checkpoint)
            .map(|outcome| outcome.map_continue(Some)),
        None => Ok(ControlFlow::Continue(None)),
    }
}
