use precision_resource_bounds::ResourceAdmission;
use precision_store::StoreWriter;
use std::ops::ControlFlow;

use super::super::editions::{PhysicalChanges, PreparedNamespaceChange, PreparedNamespaceRemoval};
use crate::derived::accounting::RowDiff;
use crate::{DerivedError, JournalError};

/// One prepared logical namespace operation, retaining source facts through the enclosing commit.
#[expect(
    clippy::large_enum_variant,
    reason = "the plan admits the storage of its operations at this size"
)]
pub(super) enum CatalogOperation<'catalog, 'memory, 'resources, A: ResourceAdmission + ?Sized> {
    Change(PreparedNamespaceChange<'catalog, 'memory, 'resources, A>),
    Remove(PreparedNamespaceRemoval<'memory, 'resources, A>),
}

impl<A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized> CatalogOperation<'_, '_, '_, A> {
    pub(super) fn physical_changes(&self) -> PhysicalChanges {
        match self {
            Self::Change(change) => change.physical_changes(),
            Self::Remove(removal) => removal.physical_changes(),
        }
    }

    pub(super) fn stage(
        &mut self,
        writer: &mut impl StoreWriter,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), RowDiff>, JournalError> {
        match self {
            Self::Change(change) => change.stage_catalog(writer, checkpoint),
            Self::Remove(removal) => removal.stage(writer, checkpoint),
        }
    }
}
