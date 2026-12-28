use std::fmt;

use super::{ResourceRun, ResourceRunError};
use crate::ResourceBound;

/// Nonduplicable prepaid capacity linked to its producing run's refusal state.
pub struct ResourceReservation {
    bound: ResourceBound,
    resources: ResourceRun,
    capacity: u64,
    consumed: u64,
}

impl fmt::Debug for ResourceReservation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ResourceReservation")
            .field("bound", &self.bound)
            .finish_non_exhaustive()
    }
}

#[bon::bon]
impl ResourceReservation {
    #[builder]
    pub(super) fn new(bound: ResourceBound, resources: ResourceRun, capacity: u64) -> Self {
        Self {
            bound,
            resources,
            capacity,
            consumed: 0,
        }
    }

    /// Allocates opaque text backing before execution from this original prepaid capacity.
    ///
    /// # Errors
    /// Original native-width accounting or actual allocation refusal.
    pub fn into_text(self) -> Result<super::ResourceText, super::ResourceTextError> {
        let capacity = usize::try_from(self.capacity).map_err(|_| {
            super::ResourceTextError::Resource(self.resources.resource_refusal(
                crate::ResourceBoundError::RepresentationOverflow {
                    bound: self.bound,
                    value: self.capacity,
                    maximum: usize::MAX as u64,
                },
            ))
        })?;
        let mut buffer = String::new();
        buffer
            .try_reserve_exact(capacity)
            .map_err(super::ResourceTextError::Allocation)?;
        Ok(super::ResourceText::new(self, buffer))
    }

    pub(super) fn belongs_to(&self, owner: &ResourceRun) -> bool {
        self.resources.same_run(owner)
    }

    /// Consumes prepaid capacity without a fresh execution or deadline admission.
    ///
    /// # Errors
    /// Exact overflow or capacity refusal, retained in the original checked run.
    pub fn consume(&mut self, additional: u64) -> Result<(), ResourceRunError> {
        self.consumed = self
            .bound
            .checked_total(self.capacity, self.consumed, additional)
            .map_err(|cause| self.resources.resource_refusal(cause))?;
        Ok(())
    }
}
