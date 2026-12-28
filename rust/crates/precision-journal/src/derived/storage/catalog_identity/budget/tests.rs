use super::*;

mod source_accounts;

struct SeparateSources {
    bounds: ResourceBounds,
    max_extent: u64,
    max_scratch: u64,
}

impl SeparateSources {
    fn check_bytes(limit: u64, attempted: u64) -> Result<(), ResourceBoundError> {
        if attempted > limit {
            return Err(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit,
                attempted,
            });
        }
        Ok(())
    }
}

impl ResourceAdmission for SeparateSources {
    type Error = ResourceBoundError;
    type Registration = ();

    fn resource_refusal(&self, cause: Self::Error) -> Self::Error {
        cause
    }

    fn check(&self, bound: ResourceBound, attempted: u64) -> Result<(), Self::Error> {
        self.bounds.check(bound, attempted)
    }

    fn check_pass_memory_extent(&self, extent: u64) -> Option<Result<(), Self::Error>> {
        Some(Self::check_bytes(self.max_extent, extent))
    }

    fn checked_total(
        &self,
        bound: ResourceBound,
        current: u64,
        additional: u64,
    ) -> Result<u64, Self::Error> {
        self.bounds.checked_total(bound, current, additional)
    }

    fn admit_source_scratch(
        &self,
        _: u64,
        additional: u64,
        (): &mut (),
    ) -> Result<(), Self::Error> {
        Self::check_bytes(self.max_scratch, additional)
    }

    fn prepare_diagnostic_retention(
        &self,
        reservations: DiagnosticReservations<'_, '_>,
        resume: &mut DiagnosticContinuation<'_>,
    ) -> Result<(), Self::Error> {
        self.bounds
            .prepare_diagnostic_retention(reservations, resume)
    }
}

#[test]
fn the_callers_scratch_and_extent_limits_never_become_local_row_outcomes() {
    let caller = SeparateSources {
        bounds: ResourceBounds::default(),
        max_extent: 96,
        max_scratch: 16,
    };
    let parent = ScopedMemory::new(&caller);
    let sibling = parent.reserve(11).unwrap();
    {
        let budget = CensusBudget::independent(&caller.bounds, &parent);
        let memory = ScopedMemory::new(&budget);
        let live = memory.reserve(200).unwrap();
        assert!(budget.check_pass_memory_extent(96).unwrap().is_ok());
        assert!(matches!(
            budget.check_pass_memory_extent(97),
            Some(Err(DerivedError::CensusAdmission(
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory,
                    limit: 96,
                    attempted: 97,
                }
            )))
        ));
        let select = |slot: &mut Option<DerivedError>, error| {
            *slot = Some(error);
        };
        let mut failure = None;
        let first = memory
            .reserve_source_scratch_with_failure(16, &mut failure, select)
            .unwrap();
        let second = memory
            .reserve_source_scratch_with_failure(12, &mut failure, select)
            .unwrap();
        assert!(parent.retained_bytes() >= sibling.retained_bytes() + live.retained_bytes() + 28);
        assert!(failure.is_none());
        drop((first, second));
        assert!(
            memory
                .reserve_source_scratch_with_failure(17, &mut failure, select)
                .is_none()
        );
        assert!(matches!(
            failure,
            Some(DerivedError::CensusAdmission(
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory,
                    limit: 16,
                    attempted: 17,
                }
            ))
        ));
        assert_eq!(
            parent.retained_bytes(),
            sibling.retained_bytes() + live.retained_bytes()
        );
    }
    assert_eq!(parent.retained_bytes(), sibling.retained_bytes());
}
