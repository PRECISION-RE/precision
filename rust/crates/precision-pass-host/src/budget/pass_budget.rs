use precision_resource_bounds::{BoundDeclarations, BoundRole, ResourceBound};

use super::RetainedPayloadReservation;
use super::constants::COLLECTION_OVERHEAD_BYTES;
use crate::{PassContext, PassStop};

/// Cumulative conservative accounting shared by the components of one pass.
pub struct PassBudget<'a> {
    context: &'a PassContext,
    overlap: Option<&'a dyn Fn() -> u64>,
    charged: u64,
}

impl std::fmt::Debug for PassBudget<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("PassBudget").finish_non_exhaustive()
    }
}

impl<'a> PassBudget<'a> {
    /// Whole-run cardinality, retained memory and queue admission used by this budget.
    #[must_use]
    pub fn resource_declarations() -> BoundDeclarations {
        [
            ResourceBound::EntryCount,
            ResourceBound::PassMemory,
            ResourceBound::QueueLength,
        ]
        .into_iter()
        .map(|bound| (bound, BoundRole::Attestation))
        .collect()
    }
    /// Accounting shared with every budget over the caller's checked context.
    pub const fn new(context: &'a PassContext) -> Self {
        Self {
            context,
            overlap: None,
            charged: 0,
        }
    }

    /// Includes live temporary bytes in each retained-payload admission.
    #[must_use]
    pub const fn with_overlap(context: &'a PassContext, overlap: &'a dyn Fn() -> u64) -> Self {
        Self {
            context,
            overlap: Some(overlap),
            charged: 0,
        }
    }

    /// Bytes this budget charged to retained memory, reservations not included.
    #[must_use]
    pub const fn charged_bytes(&self) -> u64 {
        self.charged
    }

    /// Context governing this budget.
    pub const fn context(&self) -> &'a PassContext {
        self.context
    }

    /// Charge one record and its owned payload in cumulative logical accounting.
    ///
    /// # Errors
    ///
    /// A spent deadline or exceeded cumulative entry or memory bound.
    pub fn charge<T>(&mut self, payload_bytes: usize) -> Result<(), PassStop> {
        self.charge_entries(1)?;
        self.charge_storage::<T>(payload_bytes)
    }

    /// Debits logical entries in the caller's cumulative accounting.
    ///
    /// # Errors
    /// A spent deadline, entry overflow or exceeded cumulative entry bound.
    pub fn charge_entries(&mut self, count: u64) -> Result<(), PassStop> {
        self.checkpoint()?;
        self.context.resources().charge_usage(
            ResourceBound::EntryCount,
            self.context.entry_usage(),
            count,
        )?;
        Ok(())
    }

    /// Admits retained collection storage without increasing logical entry cardinality.
    ///
    /// # Errors
    ///
    /// A spent deadline, memory overflow or exceeded cumulative memory bound.
    pub fn charge_storage<T>(&mut self, payload_bytes: usize) -> Result<(), PassStop> {
        self.charge_payload(size_of::<T>())?;
        self.charge_payload(COLLECTION_OVERHEAD_BYTES)?;
        self.charge_payload(payload_bytes)
    }

    /// Observe the cooperative deadline.
    ///
    /// # Errors
    ///
    /// [`PassStop::DeadlineReached`] after the deadline.
    pub fn checkpoint(&self) -> Result<(), PassStop> {
        self.context.checkpoint()
    }

    /// Check an additional payload against memory already charged.
    ///
    /// # Errors
    ///
    /// A memory bound exceeded by the combined storage.
    pub fn check_payload(&self, length: usize) -> Result<(), PassStop> {
        self.check_payload_bytes(u64::try_from(length).unwrap_or(u64::MAX))
    }

    fn check_payload_bytes(&self, length: u64) -> Result<(), PassStop> {
        let overlap = self.overlap.map_or(0, |overlap| overlap());
        let total = overlap.checked_add(length).ok_or_else(|| {
            self.context.resources().resource_refusal(
                precision_resource_bounds::ResourceBoundError::AccountingOverflow {
                    bound: ResourceBound::PassMemory,
                    current: overlap,
                    additional: length,
                },
            )
        })?;
        self.context
            .check_memory_overlap(total)
            .map_err(PassStop::from)
    }

    /// Retains an additional owned buffer in cumulative logical memory accounting.
    ///
    /// # Errors
    ///
    /// A spent deadline or exceeded combined memory bound.
    pub fn charge_payload(&mut self, length: usize) -> Result<(), PassStop> {
        self.charge_payload_bytes(u64::try_from(length).unwrap_or(u64::MAX))
    }

    fn charge_payload_bytes(&mut self, length: u64) -> Result<(), PassStop> {
        self.checkpoint()?;
        self.check_payload_bytes(length)?;
        self.context.resources().charge_usage(
            ResourceBound::PassMemory,
            self.context.memory_usage(),
            length,
        )?;
        self.charged = self.charged.saturating_add(length);
        Ok(())
    }

    /// Debits payload capacity before execution, retaining it for later bounded completion.
    ///
    /// Dropping the reservation does not refund this cumulative budget.
    ///
    /// # Errors
    /// Original deadline, memory overflow or combined retained-memory refusal.
    pub fn reserve_payload(&mut self, length: u64) -> Result<RetainedPayloadReservation, PassStop> {
        self.checkpoint()?;
        self.check_payload_bytes(length)?;
        let reservation = self
            .context
            .resources()
            .reserve_payload(self.context.memory_usage(), length)?;
        Ok(RetainedPayloadReservation::new(reservation))
    }

    /// Prepays a complete declared byte capacity without exposing its configured size.
    ///
    /// # Errors
    /// Original deadline, declaration, unit or cumulative memory refusal.
    pub fn reserve_payload_bound(
        &mut self,
        bound: ResourceBound,
    ) -> Result<RetainedPayloadReservation, PassStop> {
        self.reserve_payload_bound_up_to(bound, u64::MAX)
    }

    /// Prepays a proven byte maximum within the original opaque bound and cumulative budget.
    ///
    /// # Errors
    /// Original deadline, declaration, unit or cumulative memory refusal.
    pub fn reserve_payload_bound_up_to(
        &mut self,
        bound: ResourceBound,
        maximum: u64,
    ) -> Result<RetainedPayloadReservation, PassStop> {
        self.checkpoint()?;
        let reservation = self.context.resources().reserve_payload_bound_up_to(
            bound,
            self.context.memory_usage(),
            maximum,
        )?;
        self.check_payload_bytes(0)?;
        Ok(RetainedPayloadReservation::new(reservation))
    }

    /// Check the number of pending work items.
    ///
    /// # Errors
    ///
    /// A queue bound exceeded by `length`.
    pub fn queue(&self, length: usize) -> Result<(), PassStop> {
        self.context.check_bound(
            ResourceBound::QueueLength,
            u64::try_from(length).unwrap_or(u64::MAX),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Deadline;
    use precision_clock::{Clock, ManualClock};
    use precision_resource_bounds::{ResourceBounds, ResourceRunOwner};
    use std::sync::Arc;

    #[test]
    fn the_charged_bytes_are_those_admitted_by_this_budget() {
        let context = context(ResourceBounds::builder().pass_memory_bytes(10).build());
        let mut other = PassBudget::new(&context);
        other.charge_payload(3).unwrap();
        let mut budget = PassBudget::new(&context);
        budget.charge_payload(4).unwrap();
        assert!(budget.charge_payload(4).is_err());
        assert_eq!(budget.charged_bytes(), 4);
    }

    #[test]
    fn live_overlap_is_admitted_with_retained_payload() {
        let context = context(ResourceBounds::builder().pass_memory_bytes(10).build());
        let scratch = std::cell::Cell::new(4);
        let overlap = || scratch.get();
        let mut budget = PassBudget::with_overlap(&context, &overlap);
        budget.charge_payload(6).unwrap();
        scratch.set(3);
        budget.charge_payload(1).unwrap();
        scratch.set(4);
        assert!(matches!(budget.charge_payload(1), Err(PassStop::Bound(_))));
    }

    fn context(bounds: ResourceBounds) -> PassContext {
        let mut declarations = PassBudget::resource_declarations();
        declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
        let owner = ResourceRunOwner::builder()
            .bounds(&bounds)
            .declarations(&declarations)
            .build();
        PassContext::builder()
            .resources(owner.resources())
            .deadline(Deadline::starting_now(bounds.pass_time_budget()))
            .build()
    }

    #[test]
    fn bounded_completion_keeps_original_memory_deadline_and_nonduplicable_credit() {
        for expired in [false, true] {
            let bounds = ResourceBounds::builder()
                .project_record_size_bytes(1024)
                .pass_memory_bytes(64)
                .pass_time_budget_ms(100)
                .build();
            let clock = Arc::new(ManualClock::new());
            let mut declarations = PassBudget::resource_declarations();
            declarations.declare(ResourceBound::ProjectRecordSize, BoundRole::Attestation);
            declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
            let owner = ResourceRunOwner::builder()
                .bounds(&bounds)
                .declarations(&declarations)
                .build();
            let context = PassContext::builder()
                .resources(owner.resources())
                .deadline(Deadline::starting_with(
                    Arc::clone(&clock) as Arc<dyn Clock>,
                    bounds.pass_time_budget(),
                ))
                .build();
            let mut budget = PassBudget::new(&context);
            let mut reservation = budget
                .reserve_payload_bound_up_to(ResourceBound::ProjectRecordSize, 19)
                .unwrap();
            if expired {
                clock.advance(bounds.pass_time_budget());
                assert!(matches!(
                    budget.reserve_payload_bound_up_to(ResourceBound::ProjectRecordSize, 0),
                    Err(PassStop::DeadlineReached)
                ));
                reservation.charge_payload(19).unwrap();
                assert!(matches!(
                    budget.checkpoint(),
                    Err(PassStop::DeadlineReached)
                ));
            } else {
                reservation.charge_payload(19).unwrap();
                drop(reservation);
                budget.charge_payload(45).unwrap();
                assert!(matches!(
                    budget.charge_payload(1),
                    Err(PassStop::Bound(
                        precision_resource_bounds::ResourceBoundError::LimitReached {
                            bound: ResourceBound::PassMemory,
                            limit: 64,
                            attempted: 65,
                        }
                    ))
                ));
            }
        }
    }

    #[test]
    fn batched_entry_debits_share_the_original_context_and_refusal() {
        for capacity in [0, 1, 2, 257] {
            let context = context(ResourceBounds::builder().entry_count(capacity).build());
            PassBudget::new(&context).charge_entries(capacity).unwrap();
            let failure = PassBudget::new(&context).charge_entries(1).unwrap_err();
            assert!(matches!(
                failure,
                PassStop::Bound(precision_resource_bounds::ResourceBoundError::LimitReached {
                    bound: ResourceBound::EntryCount,
                    limit,
                    attempted,
                }) if limit == capacity && attempted == capacity + 1
            ));
            PassBudget::new(&context).charge_entries(0).unwrap();
            assert_eq!(
                context.resources().validate_publication(),
                Err(precision_resource_bounds::ResourceRunError::Resource(
                    precision_resource_bounds::ResourceBoundError::LimitReached {
                        bound: ResourceBound::EntryCount,
                        limit: capacity,
                        attempted: capacity + 1,
                    }
                ))
            );
        }
    }

    #[test]
    fn reserved_completion_stays_debited_after_memory_exhaustion_and_drop() {
        let bounds = ResourceBounds::builder().pass_memory_bytes(16).build();
        let context = context(bounds);
        let mut budget = PassBudget::new(&context);
        {
            let mut reservation = budget.reserve_payload(10).unwrap();
            budget.charge_payload(6).unwrap();
            assert!(budget.charge_payload(1).is_err());
            reservation.charge_payload(3).unwrap();
            assert!(reservation.charge_payload(8).is_err());
        }
        assert!(budget.charge_payload(1).is_err());
        assert!(matches!(
            budget.charge_payload(1),
            Err(PassStop::Bound(
                precision_resource_bounds::ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory,
                    limit: 16,
                    attempted: 17
                }
            ))
        ));
    }

    #[test]
    fn expired_execution_cannot_reserve_again_but_prepaid_completion_is_available() {
        let bounds = ResourceBounds::builder().pass_time_budget_ms(100).build();
        let clock = Arc::new(ManualClock::new());
        let mut declarations = PassBudget::resource_declarations();
        declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
        let owner = ResourceRunOwner::builder()
            .bounds(&bounds)
            .declarations(&declarations)
            .build();
        let context = PassContext::builder()
            .resources(owner.resources())
            .deadline(Deadline::starting_with(
                Arc::clone(&clock) as Arc<dyn Clock>,
                bounds.pass_time_budget(),
            ))
            .build();
        let mut budget = PassBudget::new(&context);
        let mut reservation = budget.reserve_payload(3).unwrap();
        clock.advance(bounds.pass_time_budget());
        assert!(matches!(
            budget.reserve_payload(0),
            Err(PassStop::DeadlineReached)
        ));
        assert!(matches!(
            budget.checkpoint(),
            Err(PassStop::DeadlineReached)
        ));
        reservation.charge_payload(3).unwrap();
        assert!(reservation.charge_payload(1).is_err());
        assert_eq!(
            context.resources().check_usage(
                ResourceBound::PassMemory,
                context.memory_usage(),
                u64::MAX
            ),
            Err(precision_resource_bounds::ResourceRunError::Resource(
                precision_resource_bounds::ResourceBoundError::AccountingOverflow {
                    bound: ResourceBound::PassMemory,
                    current: 3,
                    additional: u64::MAX
                }
            ))
        );
    }

    #[test]
    fn components_share_cumulative_entry_and_payload_accounting() {
        let bounds = ResourceBounds::builder().entry_count(1).build();
        let context = context(bounds);
        let mut budget = PassBudget::new(&context);
        assert!(budget.charge::<u32>(0).is_ok());
        assert!(matches!(budget.charge::<u32>(0), Err(PassStop::Bound(_))));
        let bounds = ResourceBounds::builder().pass_memory_bytes(130).build();
        let context = self::context(bounds);
        let mut budget = PassBudget::new(&context);
        assert!(budget.charge::<u8>(0).is_ok());
        assert!(matches!(budget.check_payload(2), Err(PassStop::Bound(_))));
    }

    #[test]
    fn retained_buffers_are_cumulative_and_overflow_is_a_typed_refusal() {
        let bounds = ResourceBounds::builder()
            .pass_memory_bytes(18)
            .entry_count(0)
            .build();
        let context = context(bounds);
        let mut budget = PassBudget::new(&context);
        assert!(budget.charge_payload(7).is_ok());
        assert!(budget.charge_payload(11).is_ok());
        assert!(matches!(
            budget.charge_payload(1),
            Err(PassStop::Bound(
                precision_resource_bounds::ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory,
                    ..
                }
            ))
        ));
        let bounds = ResourceBounds::builder()
            .pass_memory_bytes(u64::MAX)
            .entry_count(u64::MAX)
            .build();
        let context = self::context(bounds);
        let mut budget = PassBudget::new(&context);
        budget.charge_payload_bytes(u64::MAX).unwrap();
        assert!(matches!(
            budget.charge_payload(1),
            Err(PassStop::Bound(
                precision_resource_bounds::ResourceBoundError::AccountingOverflow {
                    bound: ResourceBound::PassMemory,
                    current: u64::MAX,
                    additional: 1
                }
            ))
        ));
        context
            .resources()
            .charge_usage(ResourceBound::EntryCount, context.entry_usage(), u64::MAX)
            .unwrap();
        assert!(matches!(
            budget.charge::<u8>(0),
            Err(PassStop::Bound(
                precision_resource_bounds::ResourceBoundError::AccountingOverflow {
                    bound: ResourceBound::EntryCount,
                    ..
                }
            ))
        ));
    }

    #[test]
    fn additional_representations_preserve_logical_entry_cardinality() {
        let bounds = ResourceBounds::builder().entry_count(1).build();
        let context = context(bounds);
        let mut budget = PassBudget::new(&context);
        budget.charge::<u32>(4).unwrap();
        budget.charge_storage::<u64>(8).unwrap();
        assert!(matches!(budget.charge::<u32>(0), Err(PassStop::Bound(_))));
        assert_eq!(
            context
                .resources()
                .check_usage(ResourceBound::EntryCount, context.entry_usage(), 1),
            Err(precision_resource_bounds::ResourceRunError::Resource(
                precision_resource_bounds::ResourceBoundError::LimitReached {
                    bound: ResourceBound::EntryCount,
                    limit: 1,
                    attempted: 2
                }
            ))
        );
    }
}
