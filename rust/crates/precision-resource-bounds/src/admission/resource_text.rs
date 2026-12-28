use std::fmt;

use super::{ResourceReservation, ResourceRun, ResourceRunError, ResourceTextError};

/// Opaque nonduplicable text backed by a single prepaid allocation.
///
/// Only the original trusted owner can extract the capacity-bearing String.
///
/// ```compile_fail,E0599
/// fn producer(text: precision_resource_bounds::ResourceText) {
///     let _ = text.finish();
/// }
/// ```
pub struct ResourceText {
    reservation: ResourceReservation,
    buffer: String,
}

impl fmt::Debug for ResourceText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ResourceText")
            .field("reservation", &self.reservation)
            .finish_non_exhaustive()
    }
}

impl ResourceText {
    pub(super) fn new(reservation: ResourceReservation, buffer: String) -> Self {
        Self {
            reservation,
            buffer,
        }
    }

    /// Visits accepted text without exposing or transferring its backing capacity.
    ///
    /// ```compile_fail
    /// fn escape(text: &precision_resource_bounds::ResourceText) -> &str {
    ///     text.with_content(|content| content)
    /// }
    /// ```
    pub fn with_content<R>(&self, visitor: impl FnOnce(&str) -> R) -> R {
        visitor(&self.buffer)
    }

    /// Consumes original prepaid text capacity without growth or execution admission.
    ///
    /// # Errors
    /// Original checked consumption overflow or capacity refusal.
    pub fn append(&mut self, text: &str) -> Result<(), ResourceRunError> {
        self.reservation.consume(text.len() as u64)?;
        self.buffer.push_str(text);
        Ok(())
    }

    pub(super) fn complete(self, owner: &ResourceRun) -> Result<String, ResourceTextError> {
        if !self.reservation.belongs_to(owner) {
            return Err(ResourceTextError::OwnerMismatch);
        }
        Ok(self.buffer)
    }
}

#[cfg(test)]
mod tests;
