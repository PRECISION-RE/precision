use precision_resource_bounds::{
    BoundDeclarations, BoundRole, LiveMemoryReservation, ResourceRun, ResourceRunError,
    ResourceRunOwner, ResourceUsage,
};

use super::*;

/// Route the first source request to A and the remaining requests to B.
/// Live catalogue memory is checked separately, as it is in a caller with a codec budget.
struct SourceAccounts {
    bounds: ResourceBounds,
    first: ResourceRun,
    second: ResourceRun,
    first_usage: ResourceUsage,
    second_usage: ResourceUsage,
    first_request: std::cell::Cell<bool>,
}

impl ResourceAdmission for SourceAccounts {
    type Error = ResourceRunError;
    type Registration = Option<LiveMemoryReservation>;

    fn resource_refusal(&self, cause: ResourceBoundError) -> Self::Error {
        ResourceRunError::Resource(cause)
    }

    fn check(&self, bound: ResourceBound, attempted: u64) -> Result<(), Self::Error> {
        self.bounds
            .check(bound, attempted)
            .map_err(ResourceRunError::Resource)
    }

    fn checked_total(
        &self,
        bound: ResourceBound,
        current: u64,
        additional: u64,
    ) -> Result<u64, Self::Error> {
        self.bounds
            .checked_total(bound, current, additional)
            .map_err(ResourceRunError::Resource)
    }

    fn admit_source_scratch(
        &self,
        _: u64,
        additional: u64,
        registration: &mut Self::Registration,
    ) -> Result<(), Self::Error> {
        let (run, usage) = if self.first_request.replace(false) {
            (&self.first, &self.first_usage)
        } else {
            (&self.second, &self.second_usage)
        };
        assert!(registration.is_none());
        *registration = Some(run.reserve_live_memory(usage, additional)?);
        Ok(())
    }

    fn prepare_diagnostic_retention(
        &self,
        reservations: DiagnosticReservations<'_, '_>,
        resume: &mut DiagnosticContinuation<'_>,
    ) -> Result<(), Self::Error> {
        self.bounds
            .prepare_diagnostic_retention(reservations, resume)
            .map_err(ResourceRunError::Resource)
    }
}

fn account(limit: u64) -> ResourceRunOwner {
    let declarations: BoundDeclarations = [(ResourceBound::PassMemory, BoundRole::Attestation)]
        .into_iter()
        .collect();
    let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
    ResourceRunOwner::builder()
        .bounds(&bounds)
        .declarations(&declarations)
        .build()
}

fn accounts() -> (ResourceRunOwner, ResourceRunOwner, SourceAccounts) {
    let first = account(16);
    let second = account(12);
    let caller = SourceAccounts {
        bounds: ResourceBounds::default(),
        first: first.resources(),
        second: second.resources(),
        first_usage: ResourceUsage::default(),
        second_usage: ResourceUsage::default(),
        first_request: std::cell::Cell::new(true),
    };
    (first, second, caller)
}

/// B still owns twelve bytes. A refused thirteenth must leave the numeric debit intact.
fn assert_second_account_full(
    memory: &ScopedMemory<'_, impl ResourceAdmission<Error = DerivedError>>,
) {
    let before = memory.retained_bytes();
    let mut failure = None;
    let select = |slot: &mut Option<DerivedError>, error| *slot = Some(error);
    assert!(
        memory
            .reserve_source_scratch_with_failure(1, &mut failure, select)
            .is_none()
    );
    assert!(matches!(
        failure,
        Some(DerivedError::CensusAdmission(
            ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit: 12,
                attempted: 13,
            }
        ))
    ));
    assert_eq!(memory.retained_bytes(), before);
}

#[test]
fn releasing_an_earlier_source_never_lends_the_later_sources_credit() {
    let (_first, _second, caller) = accounts();
    let parent = ScopedMemory::new(&caller);
    let sibling = parent.reserve(11).unwrap();
    {
        let budget = CensusBudget::independent(&caller.bounds, &parent);
        let memory = ScopedMemory::new(&budget);
        let live = memory.reserve(200).unwrap();
        let select = |slot: &mut Option<DerivedError>, error| *slot = Some(error);
        let mut failure = None;
        let support = memory
            .reserve_source_scratch_with_failure(16, &mut failure, select)
            .unwrap();
        let resident = memory
            .reserve_source_scratch_with_failure(12, &mut failure, select)
            .unwrap();
        drop(support);
        assert_second_account_full(&memory);
        // A can use its whole balance again, while B is still held.
        drop(
            caller
                .first
                .reserve_live_memory(&caller.first_usage, 16)
                .unwrap(),
        );
        assert_eq!(
            memory.retained_bytes(),
            live.retained_bytes() + resident.retained_bytes()
        );
        assert_eq!(
            parent.retained_bytes(),
            sibling.retained_bytes() + memory.retained_bytes()
        );
    }
    assert_eq!(parent.retained_bytes(), sibling.retained_bytes());
}

#[test]
fn returning_only_part_of_the_later_source_restores_only_that_amount() {
    let (_first, _second, caller) = accounts();
    let parent = ScopedMemory::new(&caller);
    let budget = CensusBudget::independent(&caller.bounds, &parent);
    let memory = ScopedMemory::new(&budget);
    let select = |slot: &mut Option<DerivedError>, error| *slot = Some(error);
    let mut failure = None;
    let support = memory
        .reserve_source_scratch_with_failure(16, &mut failure, select)
        .unwrap();
    let mut resident = memory
        .reserve_source_scratch_with_failure(12, &mut failure, select)
        .unwrap();
    assert!(resident.shrink(5));
    drop(support);
    let frame = memory
        .reserve_source_scratch_with_failure(5, &mut failure, select)
        .unwrap();
    assert!(failure.is_none());
    assert_eq!(parent.retained_bytes(), 12);
    assert_second_account_full(&memory);
    drop(resident);
    let tail = memory
        .reserve_source_scratch_with_failure(7, &mut failure, select)
        .unwrap();
    assert_eq!(parent.retained_bytes(), 12);
    assert_second_account_full(&memory);
    drop((tail, frame));
    budget.retain(memory.retained_bytes());
    assert_eq!(parent.retained_bytes(), 0);
    drop(
        caller
            .second
            .reserve_live_memory(&caller.second_usage, 12)
            .unwrap(),
    );
}
