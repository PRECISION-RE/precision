use precision_resource_bounds::{MemoryReservation, ResourceAdmission};
use precision_wire_model::ProjectionError;

pub(super) fn support_bytes<A: ResourceAdmission + ?Sized>() -> Result<u64, ProjectionError> {
    precision_wire_model::checked_workspace_size(
        0,
        &[
            size_of::<Result<(u64, u64), ProjectionError>>(),
            size_of::<(u64, u64)>(),
            size_of::<MemoryReservation<'_, '_, A>>(),
            size_of::<Result<MemoryReservation<'_, '_, A>, A::Error>>(),
        ],
    )
}

pub(super) fn bootstrap_bytes<A: ResourceAdmission + ?Sized>() -> Result<u64, ProjectionError> {
    precision_wire_model::checked_workspace_size(
        0,
        &[
            size_of::<Result<u64, ProjectionError>>(),
            size_of::<u64>(),
            size_of::<Result<MemoryReservation<'_, '_, A>, A::Error>>(),
            size_of::<MemoryReservation<'_, '_, A>>(),
        ],
    )
}
