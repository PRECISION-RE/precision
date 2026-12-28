use precision_resource_bounds::DetachedMemoryReservation;

/// Private custody issued by a source pass's original workspace.
pub(super) struct DiagnosticReservation(pub(super) Option<DetachedMemoryReservation>);
