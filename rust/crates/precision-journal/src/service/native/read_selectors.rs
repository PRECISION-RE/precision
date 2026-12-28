use precision_claims::ReadSelector;
use precision_pass_host::{PassBudget, PassContext, PassStop};
use precision_resource_bounds::{
    MemoryReservation, ResourceBound, ResourceBoundError, ScopedMemory,
};

const SELECTOR_GROWTH_FACTOR: usize = 2;
const SELECTOR_GROWTH_INDICES: usize = 3;
const SELECTOR_SEARCH_INDICES: usize = 4;

/// Ordered distinct selectors under the original pass and live workspace.
#[derive(Debug)]
pub struct ReadSelectors<'memory, 'resources> {
    values: Vec<ReadSelector>,
    memory: &'memory ScopedMemory<'resources, PassContext>,
    backing: MemoryReservation<'memory, 'resources, PassContext>,
    _frame: MemoryReservation<'memory, 'resources, PassContext>,
}

impl<'memory, 'resources> ReadSelectors<'memory, 'resources> {
    /// Starts a selector collection without allocating backing storage.
    ///
    /// # Errors
    /// The original checkpoint or live-memory refusal.
    pub fn new(
        memory: &'memory ScopedMemory<'resources, PassContext>,
        budget: &PassBudget<'_>,
    ) -> Result<Self, PassStop> {
        budget.checkpoint()?;
        let frame = memory
            .reserve(size_of::<Self>() as u64)
            .map_err(PassStop::from)?;
        Ok(Self {
            values: Vec::new(),
            memory,
            backing: memory.empty_reservation(),
            _frame: frame,
        })
    }

    /// Inserts one selector with checked order and admitted replacement growth.
    ///
    /// # Errors
    /// The original checkpoint, accounting, or allocation refusal.
    pub fn insert(
        &mut self,
        value: ReadSelector,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), PassStop> {
        budget.checkpoint()?;
        let _search = self
            .memory
            .reserve(size_of::<[usize; SELECTOR_SEARCH_INDICES]>() as u64)
            .map_err(PassStop::from)?;
        let mut start = 0;
        let mut end = self.values.len();
        while start < end {
            budget.checkpoint()?;
            let middle = start + (end - start) / 2;
            let existing = self.values.get(middle).ok_or_else(|| {
                PassStop::failed(std::io::Error::other(
                    "selector search escaped its ordered range",
                ))
            })?;
            match existing.cmp(&value) {
                std::cmp::Ordering::Less => start = middle + 1,
                std::cmp::Ordering::Greater => end = middle,
                std::cmp::Ordering::Equal => return Ok(()),
            }
        }
        budget.charge_entries(1)?;
        if self.values.len() == self.values.capacity() {
            return self.grow_and_insert(start, value, budget);
        }
        Self::insert_reserved(&mut self.values, start, value, budget)
    }

    fn insert_reserved(
        values: &mut Vec<ReadSelector>,
        start: usize,
        value: ReadSelector,
        budget: &PassBudget<'_>,
    ) -> Result<(), PassStop> {
        values.push(value);
        let mut position = values.len() - 1;
        while position > start {
            if let Err(cause) = budget.checkpoint() {
                // Every performed swap moved the same candidate. Removing
                // it restores the original values and their order.
                let _ = values.remove(position);
                return Err(cause);
            }
            values.swap(position - 1, position);
            position -= 1;
        }
        Ok(())
    }

    fn grow_and_insert(
        &mut self,
        start: usize,
        value: ReadSelector,
        budget: &PassBudget<'_>,
    ) -> Result<(), PassStop> {
        budget.checkpoint()?;
        let minimum = self.values.len().checked_add(1).ok_or_else(|| {
            self.memory.refuse(ResourceBoundError::AccountingOverflow {
                bound: ResourceBound::EntryCount,
                current: self.values.len() as u64,
                additional: 1,
            })
        })?;
        let capacity = self
            .values
            .capacity()
            .checked_mul(SELECTOR_GROWTH_FACTOR)
            .unwrap_or(minimum)
            .max(minimum);
        let scratch_bytes = size_of::<Vec<ReadSelector>>()
            + size_of::<MemoryReservation<'memory, 'resources, PassContext>>()
            + size_of::<[usize; SELECTOR_GROWTH_INDICES]>();
        let _scratch = self
            .memory
            .reserve(scratch_bytes as u64)
            .map_err(PassStop::from)?;
        let bytes = self
            .memory
            .checked_product(capacity as u64, size_of::<ReadSelector>() as u64)
            .map_err(PassStop::from)?;
        let replacement_backing = self.memory.reserve(bytes).map_err(PassStop::from)?;
        let mut replacement = Vec::new();
        replacement
            .try_reserve_exact(capacity)
            .map_err(PassStop::failed)?;
        for existing in &self.values {
            budget.checkpoint()?;
            replacement.push(existing.clone());
        }
        Self::insert_reserved(&mut replacement, start, value, budget)?;
        self.values = replacement;
        self.backing = replacement_backing;
        Ok(())
    }

    /// Borrows the distinct selectors in their semantic order.
    #[must_use]
    pub fn as_slice(&self) -> &[ReadSelector] {
        &self.values
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use std::time::Instant;

    use precision_binary_model::InputIdentity;
    use precision_claims::{NamespaceId, ReadSelector};
    use precision_pass_host::{Deadline, PassBudget, PassContext, PassStop};
    use precision_resource_bounds::{
        BoundRole, ResourceBound, ResourceBoundError, ResourceBounds, ResourceRunOwner,
        ScopedMemory,
    };

    use super::ReadSelectors;

    #[derive(Debug)]
    struct CheckpointClock {
        start: Instant,
        expired: Instant,
        remaining: AtomicUsize,
    }

    impl precision_clock::Clock for CheckpointClock {
        fn now(&self) -> Instant {
            let previous =
                self.remaining
                    .try_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
                        value.checked_sub(1)
                    });
            if previous.is_ok() {
                self.start
            } else {
                self.expired
            }
        }
    }

    #[test]
    fn a_stop_during_growth_or_shifting_preserves_the_original_selectors() {
        let bounds = ResourceBounds::default();
        let mut declarations = PassBudget::resource_declarations();
        declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
        let selectors = [
            ReadSelector::Selection,
            ReadSelector::Policy,
            ReadSelector::Upstream {
                namespace: NamespaceId::new(InputIdentity::from_digest([1; 32])),
            },
        ];
        let candidate = ReadSelector::Upstream {
            namespace: NamespaceId::new(InputIdentity::from_digest([0; 32])),
        };

        for count in [2, 3] {
            let mut observed_stop = false;
            let mut observed_insert = false;
            for allowed in 0..=16 {
                let start = Instant::now();
                let clock = Arc::new(CheckpointClock {
                    start,
                    expired: start + bounds.pass_time_budget(),
                    remaining: AtomicUsize::new(usize::MAX),
                });
                let owner = ResourceRunOwner::builder()
                    .bounds(&bounds)
                    .declarations(&declarations)
                    .build();
                let context = PassContext::builder()
                    .resources(owner.resources())
                    .deadline(Deadline::starting_with(
                        clock.clone(),
                        bounds.pass_time_budget(),
                    ))
                    .build();
                let memory = ScopedMemory::new(&context);
                let mut budget = PassBudget::new(&context);
                let mut collected = ReadSelectors::new(&memory, &budget).unwrap();
                for selector in selectors.iter().take(count) {
                    collected.insert(selector.clone(), &mut budget).unwrap();
                }
                assert_eq!(
                    collected.values.capacity() == collected.values.len(),
                    count == 2
                );
                let original = collected.as_slice().to_vec();
                let retained = memory.retained_bytes();
                clock.remaining.store(allowed, Ordering::Relaxed);

                match collected.insert(candidate.clone(), &mut budget) {
                    Err(PassStop::DeadlineReached) => {
                        assert_eq!(
                            collected.as_slice(),
                            original,
                            "count {count}, checkpoints {allowed}"
                        );
                        assert_eq!(memory.retained_bytes(), retained);
                        observed_stop = true;
                    }
                    Ok(()) => {
                        let mut expected = original;
                        expected.push(candidate.clone());
                        expected.sort();
                        assert_eq!(collected.as_slice(), expected);
                        observed_insert = true;
                    }
                    outcome => panic!("unexpected selector result {outcome:?}"),
                }
            }
            assert!(
                observed_stop && observed_insert,
                "the loop covers refused and completed insertion"
            );
        }
    }

    #[test]
    fn selectors_preserve_semantic_order_deduplication_and_original_refusal() {
        let bounds = ResourceBounds::default();
        let mut declarations = PassBudget::resource_declarations();
        declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
        let owner = ResourceRunOwner::builder()
            .bounds(&bounds)
            .declarations(&declarations)
            .build();
        let clock = Arc::new(precision_clock::ManualClock::new());
        let context = PassContext::builder()
            .resources(owner.resources())
            .deadline(Deadline::starting_with(
                clock.clone(),
                bounds.pass_time_budget(),
            ))
            .build();
        let memory = ScopedMemory::new(&context);
        let sibling = memory.reserve(size_of::<u64>() as u64).unwrap();
        let mut budget = PassBudget::new(&context);
        let mut selectors = ReadSelectors::new(&memory, &budget).unwrap();
        selectors
            .insert(ReadSelector::Selection, &mut budget)
            .unwrap();
        selectors.insert(ReadSelector::Policy, &mut budget).unwrap();
        selectors
            .insert(ReadSelector::Selection, &mut budget)
            .unwrap();
        let mut expected = vec![ReadSelector::Selection, ReadSelector::Policy];
        expected.sort();
        assert_eq!(selectors.as_slice(), expected);
        clock.advance(bounds.pass_time_budget());
        assert!(matches!(
            selectors.insert(ReadSelector::Policy, &mut budget),
            Err(PassStop::DeadlineReached)
        ));
        drop(selectors);
        assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
        drop(sibling);

        let low = ResourceBounds::builder().pass_memory_bytes(0).build();
        let owner = ResourceRunOwner::builder()
            .bounds(&low)
            .declarations(&declarations)
            .build();
        let context = PassContext::builder()
            .resources(owner.resources())
            .deadline(Deadline::starting_with(
                Arc::new(precision_clock::ManualClock::new()),
                low.pass_time_budget(),
            ))
            .build();
        let memory = ScopedMemory::new(&context);
        let budget = PassBudget::new(&context);
        assert!(matches!(
            ReadSelectors::new(&memory, &budget),
            Err(PassStop::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit: 0,
                ..
            }))
        ));
    }
}
