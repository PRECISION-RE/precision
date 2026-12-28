use std::marker::PhantomData;

use super::DetachedMemoryReservation;

/// Exclusive diagnostic owners accepted by their original provider for a later output.
///
/// Dropping the pending output releases the original live reservations.
/// The enclosing output keeps the represented diagnostic backing alive until it
/// has either completed or been discarded.
#[derive(Debug)]
pub struct PendingDiagnosticRetention<'workspace> {
    pub(super) reservations: Vec<DetachedMemoryReservation>,
    pub(super) _destination: Option<DetachedMemoryReservation>,
    pub(super) workspace: PhantomData<&'workspace ()>,
}

impl PendingDiagnosticRetention<'_> {
    /// Finalizes the previously authorized registrations after accepting the whole output.
    pub fn seal(mut self) {
        for reservation in &mut self.reservations {
            reservation.seal_prepared();
        }
    }
}
