use precision_resource_bounds::{ResourceReservation, ResourceRunError};

/// Nonduplicable payload capacity already charged to an execution budget.
#[derive(Debug)]
pub struct RetainedPayloadReservation {
    reservation: ResourceReservation,
}

impl RetainedPayloadReservation {
    pub(super) const fn new(reservation: ResourceReservation) -> Self {
        Self { reservation }
    }

    /// Allocates opaque text backing from original prepaid capacity before execution.
    ///
    /// # Errors
    /// Original native-width accounting or actual allocation refusal.
    pub fn into_text(
        self,
    ) -> Result<precision_resource_bounds::ResourceText, precision_resource_bounds::ResourceTextError>
    {
        self.reservation.into_text()
    }

    /// Consumes prepaid payload capacity without execution or deadline acceptance.
    ///
    /// # Errors
    /// Overflow or consumption exceeding the original reserved capacity.
    pub fn charge_payload(&mut self, length: usize) -> Result<(), ResourceRunError> {
        self.reservation
            .consume(u64::try_from(length).unwrap_or(u64::MAX))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_resource_bounds::{
        BoundRole, ResourceBound, ResourceBoundError, ResourceBounds, ResourceRunOwner,
        ResourceUsage,
    };

    #[test]
    fn exact_capacity_is_consumed_once_and_a_refusal_preserves_remaining_credit() {
        let owner = ResourceRunOwner::builder()
            .bounds(&ResourceBounds::default())
            .declarations(
                &[(ResourceBound::PassMemory, BoundRole::Attestation)]
                    .into_iter()
                    .collect(),
            )
            .build();
        let mut reservation = RetainedPayloadReservation::new(
            owner
                .resources()
                .reserve_payload(&ResourceUsage::default(), 10)
                .unwrap(),
        );
        reservation.charge_payload(7).unwrap();
        assert_eq!(
            reservation.charge_payload(4),
            Err(ResourceRunError::Resource(
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory,
                    limit: 10,
                    attempted: 11
                }
            ))
        );
        reservation.charge_payload(3).unwrap();
        assert_eq!(
            reservation.charge_payload(1),
            Err(ResourceRunError::Resource(
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory,
                    limit: 10,
                    attempted: 11
                }
            ))
        );
        assert!(owner.validate_publication().is_err());
    }
}
