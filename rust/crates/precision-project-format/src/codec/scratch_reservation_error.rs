use precision_resource_bounds::MemoryDetachError;

/// Original refusal while preparing an independent source scratch receipt.
#[derive(Debug, thiserror::Error)]
pub enum ScratchReservationError<Admission: std::error::Error + 'static> {
    /// Original workspace admission refusal.
    #[error("source scratch workspace refused")]
    Admission(#[source] Admission),
    /// Receipt backing layout cannot be represented.
    #[error("source scratch receipt layout cannot be represented")]
    Layout,
    /// Allocator refusal for the receipt backing.
    #[error("source scratch receipt allocation failed")]
    Allocation(#[source] triomphe::AllocError),
    /// Original ownership-transfer refusal.
    #[error("source scratch ownership transfer failed")]
    Detach(#[source] MemoryDetachError<Admission>),
    /// Original scoped preparation refusal.
    #[error("source scratch preparation projection failed")]
    Projection(#[source] precision_wire_model::ProjectionError),
}
