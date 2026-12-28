use precision_resource_bounds::DetachedMemoryReservation;

/// Exclusive backing and debits for one managed source scratch grant.
pub(super) struct ScratchReservationBacking {
    pub(super) payload: Option<DetachedMemoryReservation>,
    pub(super) control: Option<DetachedMemoryReservation>,
    pub(super) release_diagnostic: &'static str,
}
