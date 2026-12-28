use super::run_bound::RunBound;
use super::{
    BoundDeclarations, LiveMemoryReservation, ResourceLimit, ResourceRun, ResourceRunError,
    ResourceRunOwner, ResourceUsage, RootResourceScopeError,
};
use crate::{ResourceBound, ResourceBounds};

const ROOT_USAGE_ACCOUNTS: usize = 2;

/// Original checked run and its live root storage.
#[derive(Debug)]
pub struct RootResourceScope {
    owner: ResourceRunOwner,
    entries: ResourceUsage,
    memory: ResourceUsage,
    _storage: LiveMemoryReservation,
}

impl RootResourceScope {
    /// Admits the enclosing frame and original account storage before construction.
    ///
    /// # Errors
    /// The original resource refusal, an unrepresentable layout or a bounds allocation failure.
    pub fn new(
        bounds: &ResourceBounds,
        declarations: &BoundDeclarations,
        enclosing_frame_bytes: usize,
        bootstrap_frame_bytes: usize,
    ) -> Result<
        (
            std::sync::Arc<Self>,
            LiveMemoryReservation,
            LiveMemoryReservation,
        ),
        RootResourceScopeError,
    > {
        let count = declarations.iter().count();
        if !declarations
            .iter()
            .any(|(bound, _)| bound == ResourceBound::PassMemory)
        {
            return Err(RootResourceScopeError::Resource(
                ResourceRunError::Undeclared {
                    bound: ResourceBound::PassMemory,
                },
            ));
        }
        let bounds_bytes = count
            .checked_mul(size_of::<(ResourceBound, RunBound)>())
            .ok_or(RootResourceScopeError::LayoutOverflow)?;
        let storage = ResourceRun::fixed_memory_bytes()
            .and_then(|bytes| {
                ResourceUsage::fixed_memory_bytes()?
                    .checked_mul(ROOT_USAGE_ACCOUNTS)?
                    .checked_add(bytes)
            })
            .and_then(|bytes| bytes.checked_add(super::arc_allocation::requested_bytes::<Self>()?))
            .and_then(|bytes| bytes.checked_add(bounds_bytes))
            .and_then(|bytes| u64::try_from(bytes).ok())
            .ok_or(RootResourceScopeError::LayoutOverflow)?;
        let frame = u64::try_from(enclosing_frame_bytes)
            .map_err(|_| RootResourceScopeError::LayoutOverflow)?;
        let live = bounds
            .checked_total(ResourceBound::PassMemory, storage, frame)
            .map_err(ResourceRunError::from)
            .map_err(RootResourceScopeError::Resource)?;
        let scratch = size_of::<Vec<(ResourceBound, RunBound)>>()
            .checked_add(size_of::<Self>())
            .and_then(|bytes| {
                bytes.checked_add(size_of::<
                    Result<
                        (
                            std::sync::Arc<Self>,
                            LiveMemoryReservation,
                            LiveMemoryReservation,
                        ),
                        RootResourceScopeError,
                    >,
                >())
            })
            .and_then(|bytes| bytes.checked_add(bootstrap_frame_bytes))
            .and_then(|bytes| u64::try_from(bytes).ok())
            .ok_or(RootResourceScopeError::LayoutOverflow)?;
        let initial = bounds
            .checked_total(ResourceBound::PassMemory, live, scratch)
            .map_err(ResourceRunError::from)
            .map_err(RootResourceScopeError::Resource)?;

        let mut run_bounds = Vec::new();
        run_bounds
            .try_reserve_exact(count)
            .map_err(RootResourceScopeError::Allocation)?;
        for (bound, role) in declarations.iter() {
            run_bounds.push((
                bound,
                RunBound::builder()
                    .role(role)
                    .limit(ResourceLimit::new(bounds.limit(bound)))
                    .build(),
            ));
        }
        let owner = ResourceRunOwner::from_prepared(run_bounds);
        owner
            .resources()
            .check(ResourceBound::PassMemory, initial)
            .map_err(RootResourceScopeError::Resource)?;
        let entries = ResourceUsage::default();
        let memory = ResourceUsage::with_initial_live(initial);
        let storage_guard =
            LiveMemoryReservation::from_initial_live(owner.resources(), memory.clone(), storage);
        let scope = std::sync::Arc::new(Self {
            owner,
            entries,
            memory,
            _storage: storage_guard,
        });
        scope
            .owner
            .resources()
            .bind_root_scope(&scope, &scope.memory, &scope.entries);
        let frame_guard = LiveMemoryReservation::from_initial_live(
            scope.owner.resources(),
            scope.memory(),
            frame,
        );
        let scratch_guard = LiveMemoryReservation::from_initial_live(
            scope.owner.resources(),
            scope.memory(),
            scratch,
        );
        Ok((scope, frame_guard, scratch_guard))
    }

    /// Trusted owner of this original run.
    #[must_use]
    pub const fn owner(&self) -> &ResourceRunOwner {
        &self.owner
    }

    /// Original cumulative entry account.
    #[must_use]
    pub fn entries(self: &std::sync::Arc<Self>) -> ResourceUsage {
        self.entries
            .clone()
            .retain_root_scope(std::sync::Arc::clone(self))
    }

    /// Original cumulative and live memory account.
    #[must_use]
    pub fn memory(self: &std::sync::Arc<Self>) -> ResourceUsage {
        self.memory
            .clone()
            .retain_root_scope(std::sync::Arc::clone(self))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BoundRole, ResourceBoundError};

    fn arc_layout<T>() -> usize {
        std::alloc::Layout::new::<[std::sync::atomic::AtomicUsize; 2]>()
            .extend(std::alloc::Layout::new::<T>())
            .unwrap()
            .0
            .pad_to_align()
            .size()
    }

    #[test]
    fn root_construction_admits_exact_layout_and_preserves_live_siblings() {
        assert!(
            size_of::<
                Result<
                    (
                        std::sync::Arc<RootResourceScope>,
                        LiveMemoryReservation,
                        LiveMemoryReservation
                    ),
                    RootResourceScopeError,
                >,
            >() >= size_of::<std::sync::Arc<RootResourceScope>>()
                + 2 * size_of::<LiveMemoryReservation>()
        );
        let declarations: BoundDeclarations = [(ResourceBound::PassMemory, BoundRole::Attestation)]
            .into_iter()
            .collect();
        let frame = size_of::<RootResourceScope>();
        let live = arc_layout::<super::super::resource_run::RunState>()
            + arc_layout::<super::super::usage_root::UsageRoot>() * 2
            + arc_layout::<RootResourceScope>()
            + size_of::<(ResourceBound, RunBound)>()
            + frame;
        let scratch = size_of::<Vec<(ResourceBound, RunBound)>>()
            + size_of::<RootResourceScope>()
            + size_of::<
                Result<
                    (
                        std::sync::Arc<RootResourceScope>,
                        LiveMemoryReservation,
                        LiveMemoryReservation,
                    ),
                    RootResourceScopeError,
                >,
            >();
        let limit = u64::try_from(live + scratch).unwrap();
        let mut bounds = ResourceBounds::default();
        bounds.set_limit(ResourceBound::PassMemory, limit - 1);
        assert!(matches!(
            RootResourceScope::new(&bounds, &declarations, frame, 0),
            Err(RootResourceScopeError::Resource(ResourceRunError::Resource(
                ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: actual, attempted }
            ))) if actual == limit - 1 && attempted == limit
        ));

        bounds.set_limit(ResourceBound::PassMemory, limit);
        let (scope, frame_guard, scratch_guard) =
            RootResourceScope::new(&bounds, &declarations, frame, 0).unwrap();
        drop(scratch_guard);
        let resources = scope.owner().resources();
        let memory = scope.memory();
        let sibling = resources
            .reserve_live_memory(&memory, u64::try_from(scratch).unwrap())
            .unwrap();
        assert!(matches!(
            resources.check_usage(ResourceBound::PassMemory, &memory, 1),
            Err(ResourceRunError::Resource(ResourceBoundError::LimitReached { limit: actual, attempted, .. }))
                if actual == limit && attempted == limit + 1
        ));
        drop(sibling);
        drop(frame_guard);
        drop(scope);

        bounds.set_limit(ResourceBound::PassMemory, limit + 1);
        let (raised, frame_guard, scratch_guard) =
            RootResourceScope::new(&bounds, &declarations, frame, 0).unwrap();
        drop(scratch_guard);
        let root_lifetime = std::sync::Arc::downgrade(&raised);
        let resources = raised.owner().resources();
        let memory = raised.memory();
        let sibling = resources
            .reserve_live_memory(&memory, u64::try_from(scratch + 1).unwrap())
            .unwrap();
        drop(sibling);
        drop(frame_guard);
        drop(raised);
        assert!(root_lifetime.upgrade().is_some());
        assert!(
            resources
                .check_usage(
                    ResourceBound::PassMemory,
                    &memory,
                    u64::try_from(frame + scratch + 1).unwrap(),
                )
                .is_ok()
        );
        drop(memory);
        assert!(root_lifetime.upgrade().is_none());
    }

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn root_frame_overflow_preserves_the_original_operands() {
        let declarations: BoundDeclarations = [(ResourceBound::PassMemory, BoundRole::Attestation)]
            .into_iter()
            .collect();
        let mut bounds = ResourceBounds::default();
        bounds.set_limit(ResourceBound::PassMemory, u64::MAX);
        let storage = arc_layout::<super::super::resource_run::RunState>()
            + arc_layout::<super::super::usage_root::UsageRoot>() * 2
            + arc_layout::<RootResourceScope>()
            + size_of::<(ResourceBound, RunBound)>();
        assert!(matches!(
            RootResourceScope::new(&bounds, &declarations, usize::MAX, 0),
            Err(RootResourceScopeError::Resource(ResourceRunError::Resource(
                ResourceBoundError::AccountingOverflow {
                    bound: ResourceBound::PassMemory, current, additional: u64::MAX,
                }
            ))) if current == storage as u64
        ));
    }

    #[test]
    fn raw_run_uses_the_original_root_account() {
        let declarations: BoundDeclarations = [(ResourceBound::PassMemory, BoundRole::Attestation)]
            .into_iter()
            .collect();
        let frame = size_of::<RootResourceScope>();
        let live = arc_layout::<super::super::resource_run::RunState>()
            + arc_layout::<super::super::usage_root::UsageRoot>() * 2
            + arc_layout::<RootResourceScope>()
            + size_of::<(ResourceBound, RunBound)>()
            + frame;
        let scratch = size_of::<Vec<(ResourceBound, RunBound)>>()
            + size_of::<RootResourceScope>()
            + size_of::<
                Result<
                    (
                        std::sync::Arc<RootResourceScope>,
                        LiveMemoryReservation,
                        LiveMemoryReservation,
                    ),
                    RootResourceScopeError,
                >,
            >();
        let limit = u64::try_from(live + scratch).unwrap();
        let mut bounds = ResourceBounds::default();
        bounds.set_limit(ResourceBound::PassMemory, limit);
        let (scope, _frame_guard, scratch_guard) =
            RootResourceScope::new(&bounds, &declarations, frame, 0).unwrap();
        drop(scratch_guard);
        let run = scope.owner().resources();
        let first = super::super::ScopedMemory::new(&run);
        let second = super::super::ScopedMemory::new(&run);
        let _sibling = first.reserve(u64::try_from(scratch).unwrap()).unwrap();
        assert!(matches!(
            second.reserve(1),
            Err(ResourceRunError::Resource(ResourceBoundError::LimitReached { limit: actual, attempted, .. }))
                if actual == limit && attempted == limit + 1
        ));

        let (other, _other_frame, _other_scratch) =
            RootResourceScope::new(&bounds, &declarations, frame, 0).unwrap();
        assert!(matches!(
            other.owner().resources().check_usage(
                ResourceBound::PassMemory,
                &ResourceUsage::default(),
                0
            ),
            Err(ResourceRunError::MemoryAccountMismatch)
        ));

        let entry_declarations: BoundDeclarations = [
            (ResourceBound::PassMemory, BoundRole::Attestation),
            (ResourceBound::EntryCount, BoundRole::Attestation),
        ]
        .into_iter()
        .collect();
        let (entry_scope, _frame, _scratch) =
            RootResourceScope::new(&ResourceBounds::default(), &entry_declarations, frame, 0)
                .unwrap();
        let entry_run = entry_scope.owner().resources();
        entry_run
            .charge_usage(ResourceBound::EntryCount, &entry_scope.entries(), 1)
            .unwrap();
        assert!(matches!(
            entry_run.charge_usage(ResourceBound::EntryCount, &ResourceUsage::default(), 1),
            Err(ResourceRunError::EntryAccountMismatch)
        ));

        let (prior, _frame, _scratch) =
            RootResourceScope::new(&ResourceBounds::default(), &entry_declarations, frame, 0)
                .unwrap();
        let prior_run = prior.owner().resources();
        let original = ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            limit: 7,
            attempted: 8,
        };
        assert_eq!(
            prior_run.resource_refusal(original),
            ResourceRunError::Resource(original)
        );
        assert_eq!(
            prior_run.charge_usage(ResourceBound::EntryCount, &ResourceUsage::default(), 1),
            Err(ResourceRunError::Resource(original)),
        );

        let (released, frame_guard, scratch_guard) =
            RootResourceScope::new(&ResourceBounds::default(), &declarations, frame, 0).unwrap();
        let released_run = released.owner().resources();
        drop(scratch_guard);
        drop(frame_guard);
        drop(released);
        let released_memory = super::super::ScopedMemory::new(&released_run);
        assert!(matches!(
            released_memory.reserve(1),
            Err(ResourceRunError::MemoryAccountMismatch)
        ));
    }

    #[test]
    fn elapsed_original_deadline_precedes_account_mismatch() {
        let declarations: BoundDeclarations = [
            (ResourceBound::PassMemory, BoundRole::Attestation),
            (ResourceBound::PassTimeBudget, BoundRole::Attestation),
        ]
        .into_iter()
        .collect();
        let bounds = ResourceBounds::default();
        let (scope, _frame, _scratch) =
            RootResourceScope::new(&bounds, &declarations, size_of::<RootResourceScope>(), 0)
                .unwrap();
        let clock = std::sync::Arc::new(precision_clock::ManualClock::new());
        let deadline =
            precision_clock::Deadline::starting_with(clock.clone(), bounds.pass_time_budget());
        let run = scope.owner().resources();
        run.bind_deadline(&deadline).unwrap();
        clock.advance(bounds.pass_time_budget());
        assert_eq!(
            run.check_usage(ResourceBound::PassMemory, &ResourceUsage::default(), 0),
            Err(ResourceRunError::Stopped {
                bound: ResourceBound::PassTimeBudget
            }),
        );
    }

    #[test]
    fn elapsed_root_deadline_refuses_direct_live_admission() {
        let declarations: BoundDeclarations = [
            (ResourceBound::PassMemory, BoundRole::Attestation),
            (ResourceBound::PassTimeBudget, BoundRole::Attestation),
        ]
        .into_iter()
        .collect();
        let bounds = ResourceBounds::default();
        let (scope, frame, scratch) =
            RootResourceScope::new(&bounds, &declarations, size_of::<RootResourceScope>(), 0)
                .unwrap();
        let clock = std::sync::Arc::new(precision_clock::ManualClock::new());
        let deadline =
            precision_clock::Deadline::starting_with(clock.clone(), bounds.pass_time_budget());
        let run = scope.owner().resources();
        run.bind_deadline(&deadline).unwrap();
        let workspace = super::super::ScopedMemory::new(&run);
        let mut earlier = workspace.reserve(1).unwrap();
        clock.advance(bounds.pass_time_budget());
        assert!(matches!(
            workspace.reserve(1),
            Err(ResourceRunError::Stopped {
                bound: ResourceBound::PassTimeBudget
            })
        ));
        assert!(earlier.adopt().unwrap());
        drop(earlier);
        drop(scratch);
        drop(frame);
    }

    #[test]
    fn local_source_checkpoint_preserves_the_root_deadline_without_readmitting_memory() {
        let declarations: BoundDeclarations = [
            (ResourceBound::PassMemory, BoundRole::Attestation),
            (ResourceBound::PassTimeBudget, BoundRole::Attestation),
        ]
        .into_iter()
        .collect();
        let bounds = ResourceBounds::default();
        let (scope, _frame, scratch) =
            RootResourceScope::new(&bounds, &declarations, size_of::<RootResourceScope>(), 0)
                .unwrap();
        drop(scratch);
        let clock = std::sync::Arc::new(precision_clock::ManualClock::new());
        let deadline =
            precision_clock::Deadline::starting_with(clock.clone(), bounds.pass_time_budget());
        let run = scope.owner().resources();
        run.bind_deadline(&deadline).unwrap();
        let workspace = super::super::ScopedMemory::new(&run);
        let sibling = workspace.reserve(7).unwrap();
        let resident = workspace.reserve(11).unwrap();
        assert_eq!(
            crate::ResourceAdmission::local_source_checkpoint(&run),
            Some(Ok(()))
        );
        assert_eq!(workspace.retained_bytes(), 18);

        clock.advance(bounds.pass_time_budget());
        assert_eq!(
            crate::ResourceAdmission::local_source_checkpoint(&run),
            Some(Err(ResourceRunError::Stopped {
                bound: ResourceBound::PassTimeBudget
            })),
        );
        assert_eq!(workspace.retained_bytes(), 18);
        drop(resident);
        assert_eq!(workspace.retained_bytes(), 7);
        drop(sibling);
        assert_eq!(workspace.retained_bytes(), 0);
    }

    #[test]
    fn inherited_root_deadline_refuses_producer_live_admission() {
        let declarations: BoundDeclarations = [
            (ResourceBound::PassMemory, BoundRole::Attestation),
            (ResourceBound::PassTimeBudget, BoundRole::Attestation),
        ]
        .into_iter()
        .collect();
        let parent_bounds = ResourceBounds::builder().pass_time_budget_ms(50).build();
        let producer_bounds = ResourceBounds::builder().pass_time_budget_ms(100).build();
        let (root, _frame, scratch) = RootResourceScope::new(
            &parent_bounds,
            &declarations,
            size_of::<RootResourceScope>(),
            0,
        )
        .unwrap();
        drop(scratch);
        let clock = std::sync::Arc::new(precision_clock::ManualClock::new());
        let parent_deadline = precision_clock::Deadline::starting_with(
            clock.clone(),
            parent_bounds.pass_time_budget(),
        );
        let parent = root.owner().resources();
        parent.bind_deadline(&parent_deadline).unwrap();
        let (producer, usage) = ResourceRunOwner::new_producer(
            &producer_bounds,
            &declarations,
            &parent,
            &root.memory(),
            &mut || Ok::<(), std::io::Error>(()),
        )
        .unwrap();
        let run = producer.resources();
        run.bind_deadline(&parent_deadline.with_budget(producer_bounds.pass_time_budget()))
            .unwrap();
        let before = {
            let memory = root.memory();
            let state = memory.lock();
            (state.live, state.retained)
        };
        clock.advance(parent_bounds.pass_time_budget());
        assert!(matches!(
            run.check_composite_live_memory(&usage, None, 1),
            Err(ResourceRunError::Stopped {
                bound: ResourceBound::PassTimeBudget
            })
        ));
        assert!(run.validate_publication().is_ok());
        let memory = root.memory();
        let state = memory.lock();
        assert_eq!((state.live, state.retained), before);
        drop(state);
    }

    #[test]
    fn generic_accounting_and_root_publication_keep_their_distinct_refusals() {
        let declarations: BoundDeclarations = [(ResourceBound::PassMemory, BoundRole::Attestation)]
            .into_iter()
            .collect();
        let bounds = ResourceBounds::default();
        let (root, _frame, scratch) =
            RootResourceScope::new(&bounds, &declarations, size_of::<RootResourceScope>(), 0)
                .unwrap();
        drop(scratch);
        let parent = root.owner().resources();
        let (producer, usage) = ResourceRunOwner::new_producer(
            &bounds,
            &declarations,
            &parent,
            &root.memory(),
            &mut || Ok::<(), std::io::Error>(()),
        )
        .unwrap();
        let supplemental = ResourceRunOwner::builder()
            .bounds(&bounds)
            .declarations(&declarations)
            .build();
        let first = ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            limit: 10,
            attempted: 11,
        };
        let second = ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            limit: 20,
            attempted: 21,
        };
        let third = ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            limit: 30,
            attempted: 31,
        };
        let run = producer.resources();
        let before = {
            let memory = root.memory();
            let state = memory.lock();
            (state.live, state.retained)
        };
        supplemental.resources().resource_refusal(second);
        parent.resource_refusal(third);
        assert_eq!(
            run.check_composite_live_memory(&usage, Some(&supplemental.resources()), 1),
            Err(ResourceRunError::Resource(third)),
        );
        run.resource_refusal(first);
        assert_eq!(
            usage.validate_execution(&run),
            Err(ResourceRunError::Resource(first)),
        );
        let memory = root.memory();
        let state = memory.lock();
        assert_eq!((state.live, state.retained), before);
        drop(state);
    }

    #[test]
    fn root_repeated_facades_are_checked_once_before_account_mutation() {
        #[derive(Debug)]
        struct CountingClock {
            instant: std::time::Instant,
            calls: std::sync::atomic::AtomicUsize,
        }
        impl precision_clock::Clock for CountingClock {
            fn now(&self) -> std::time::Instant {
                self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                self.instant
            }
        }
        let declarations: BoundDeclarations = [
            (ResourceBound::PassMemory, BoundRole::Attestation),
            (ResourceBound::PassTimeBudget, BoundRole::Attestation),
        ]
        .into_iter()
        .collect();
        let bounds = ResourceBounds::default();
        let (root, _frame, scratch) =
            RootResourceScope::new(&bounds, &declarations, size_of::<RootResourceScope>(), 0)
                .unwrap();
        drop(scratch);
        let clock = std::sync::Arc::new(CountingClock {
            instant: std::time::Instant::now(),
            calls: std::sync::atomic::AtomicUsize::new(0),
        });
        let deadline =
            precision_clock::Deadline::starting_with(clock.clone(), bounds.pass_time_budget());
        let parent = root.owner().resources();
        parent.bind_deadline(&deadline).unwrap();
        let (producer, usage) = ResourceRunOwner::new_producer(
            &bounds,
            &declarations,
            &parent,
            &root.memory(),
            &mut || Ok::<(), std::io::Error>(()),
        )
        .unwrap();
        let run = producer.resources();
        run.bind_deadline(&deadline).unwrap();
        clock.calls.store(0, std::sync::atomic::Ordering::SeqCst);
        let mut registration = None;
        run.admit_composite_live_memory(&usage, Some(&run), Some(&parent), &mut registration, 1)
            .unwrap();
        assert_eq!(clock.calls.load(std::sync::atomic::Ordering::SeqCst), 2);
        drop(registration);
    }

    #[test]
    fn prior_root_refusal_precedes_a_foreign_live_guard() {
        let declarations: BoundDeclarations = [(ResourceBound::PassMemory, BoundRole::Attestation)]
            .into_iter()
            .collect();
        let bounds = ResourceBounds::default();
        let (first, _first_frame, _first_scratch) =
            RootResourceScope::new(&bounds, &declarations, size_of::<RootResourceScope>(), 0)
                .unwrap();
        let (second, _second_frame, _second_scratch) =
            RootResourceScope::new(&bounds, &declarations, size_of::<RootResourceScope>(), 0)
                .unwrap();
        let first_run = first.owner().resources();
        let mut foreign = second
            .owner()
            .resources()
            .reserve_live_memory(&second.memory(), 1)
            .unwrap();
        let original = ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            limit: 7,
            attempted: 8,
        };
        assert_eq!(
            first_run.resource_refusal(original),
            ResourceRunError::Resource(original)
        );
        assert_eq!(
            first_run.grow_live_memory(&first.memory(), &mut foreign, 1),
            Err(ResourceRunError::Resource(original)),
        );
    }

    #[test]
    fn checked_live_release_preserves_an_underflowing_reservation() {
        let declarations: BoundDeclarations = [(ResourceBound::PassMemory, BoundRole::Attestation)]
            .into_iter()
            .collect();
        let (scope, _frame, _scratch) = RootResourceScope::new(
            &ResourceBounds::default(),
            &declarations,
            size_of::<RootResourceScope>(),
            0,
        )
        .unwrap();
        let resources = scope.owner().resources();
        let memory = scope.memory();
        let mut reservation = resources.reserve_live_memory(&memory, 3).unwrap();
        assert_eq!(reservation.try_shrink(4), Ok(false));
        assert_eq!(reservation.try_shrink(3), Ok(true));
        assert_eq!(reservation.try_shrink(1), Ok(false));
    }

    #[test]
    fn checked_live_release_returns_the_original_account_failure() {
        let declarations: BoundDeclarations = [(ResourceBound::PassMemory, BoundRole::Attestation)]
            .into_iter()
            .collect();
        let (scope, _frame, _scratch) = RootResourceScope::new(
            &ResourceBounds::default(),
            &declarations,
            size_of::<RootResourceScope>(),
            0,
        )
        .unwrap();
        let resources = scope.owner().resources();
        let memory = scope.memory();
        let mut reservation = resources.reserve_live_memory(&memory, 3).unwrap();
        let prior = {
            let mut state = memory.root().state.lock().unwrap();
            let prior = state.live;
            state.live = 0;
            prior
        };
        assert_eq!(
            reservation.try_shrink(3),
            Err(ResourceRunError::MemoryAccountMismatch)
        );
        memory.root().state.lock().unwrap().live = prior;
        assert_eq!(reservation.try_shrink(3), Ok(true));
    }

    #[test]
    fn checked_live_release_keeps_an_earlier_root_refusal() {
        let declarations: BoundDeclarations = [(ResourceBound::PassMemory, BoundRole::Attestation)]
            .into_iter()
            .collect();
        let (scope, _frame, _scratch) = RootResourceScope::new(
            &ResourceBounds::default(),
            &declarations,
            size_of::<RootResourceScope>(),
            0,
        )
        .unwrap();
        let resources = scope.owner().resources();
        let memory = scope.memory();
        let mut reservation = resources.reserve_live_memory(&memory, 3).unwrap();
        let original = ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            limit: 7,
            attempted: 8,
        };
        assert_eq!(
            resources.resource_refusal(original),
            ResourceRunError::Resource(original)
        );
        let prior = {
            let mut state = memory.root().state.lock().unwrap();
            let prior = state.live;
            state.live = 0;
            prior
        };
        assert_eq!(
            reservation.try_shrink(3),
            Err(ResourceRunError::Resource(original))
        );
        memory.root().state.lock().unwrap().live = prior;
        assert_eq!(reservation.try_shrink(3), Ok(true));
    }
}
