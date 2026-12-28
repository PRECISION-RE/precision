use crate::ResourceBounds;

use super::{BoundDeclarations, ResourceRun, ResourceRunError, RunAttestation};

/// Trusted construction and observation of a producer's shared resource run.
///
/// Producers receive only the capability returned by [`Self::resources`].
#[derive(Debug)]
pub struct ResourceRunOwner(ResourceRun);

#[bon::bon]
impl ResourceRunOwner {
    pub(super) fn from_prepared(
        bounds: Vec<(crate::ResourceBound, super::run_bound::RunBound)>,
    ) -> Self {
        Self(ResourceRun::from_prepared(bounds))
    }

    /// Creates a producer with its original parent memory authority before use.
    ///
    /// # Errors
    /// Original checkpoint, declaration, memory admission or allocation refusal.
    pub fn new_producer<E>(
        bounds: &ResourceBounds,
        declarations: &BoundDeclarations,
        parent_run: &ResourceRun,
        parent_usage: &super::ResourceUsage,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<(Self, super::ResourceUsage), super::ProducerMemoryBindingError<E>>
    where
        E: std::error::Error + 'static,
    {
        parent_usage
            .validate_execution(parent_run)
            .map_err(super::ProducerMemoryBindingError::Resource)?;
        if parent_usage.producer().is_none() {
            parent_run
                .validate_publication()
                .map_err(super::ProducerMemoryBindingError::Resource)?;
        }
        let prepared = super::producer_memory_preparation::ProducerMemoryPreparation::prepare(
            bounds,
            declarations,
            parent_run,
            parent_usage,
            checkpoint,
        )?;
        let super::producer_memory_preparation::ProducerMemoryPreparation {
            binding,
            bounds: run_bounds,
            live,
            overlap,
            _scratch: scratch,
        } = prepared;
        checkpoint().map_err(super::ProducerMemoryBindingError::Stopped)?;
        let owner = Self(ResourceRun::from_prepared(run_bounds));
        owner
            .0
            .check(crate::ResourceBound::PassMemory, overlap)
            .map_err(super::ProducerMemoryBindingError::Resource)?;
        if let Err(binding) = owner.0.install_producer_memory(binding, live) {
            drop(binding);
            return Err(super::ProducerMemoryBindingError::AlreadyBound);
        }
        let usage = super::ResourceUsage::for_producer(parent_usage, owner.resources());
        drop(scratch);
        Ok((owner, usage))
    }

    /// Checks that an enclosing context is the bound original parent authority.
    #[must_use]
    pub fn has_original_parent(
        &self,
        parent_run: &ResourceRun,
        parent_usage: &super::ResourceUsage,
    ) -> bool {
        self.0.producer_memory().is_some_and(|binding| {
            binding.parent.same_account(parent_usage)
                && binding
                    .ancestors
                    .first()
                    .is_some_and(|scope| scope.facade.same_run(parent_run))
        })
    }

    /// Validates the original parent authority and records a mismatch on this producer.
    ///
    /// # Errors
    /// The supplied run and memory do not identify the original parent.
    pub fn validate_original_parent(
        &self,
        parent_run: &ResourceRun,
        parent_usage: &super::ResourceUsage,
    ) -> Result<(), ResourceRunError> {
        if self.has_original_parent(parent_run, parent_usage) {
            Ok(())
        } else {
            Err(self.0.refuse(ResourceRunError::MemoryAccountMismatch))
        }
    }

    /// Checks that memory belongs to this producer and its original root.
    #[must_use]
    pub fn owns_producer_memory(&self, usage: &super::ResourceUsage) -> bool {
        self.0.producer_memory().is_some_and(|binding| {
            let expected = super::ResourceUsage::for_producer(&binding.parent, self.resources());
            expected.same_account(usage)
        })
    }

    /// Validates the producer account and records an authority mismatch.
    ///
    /// # Errors
    /// The supplied usage is not this producer's original account.
    pub fn validate_producer_memory(
        &self,
        usage: &super::ResourceUsage,
    ) -> Result<(), ResourceRunError> {
        if self.owns_producer_memory(usage) {
            Ok(())
        } else {
            Err(self.0.refuse(ResourceRunError::MemoryAccountMismatch))
        }
    }

    /// Original producer account, including its inherited parent authority.
    ///
    /// # Errors
    /// The owner was not created with an original producer memory binding.
    pub fn producer_memory(&self) -> Result<super::ResourceUsage, ResourceRunError> {
        let binding = self
            .0
            .producer_memory()
            .ok_or_else(|| self.0.refuse(ResourceRunError::MemoryAccountMismatch))?;
        Ok(super::ResourceUsage::for_producer(
            &binding.parent,
            self.resources(),
        ))
    }

    /// Projects configured capacities onto the producer's declared resources.
    #[must_use]
    #[builder]
    pub fn new(bounds: &ResourceBounds, declarations: &BoundDeclarations) -> Self {
        Self(ResourceRun::new(bounds, declarations))
    }

    /// Admission capability without access to whole-run capacities or trusted observation.
    #[must_use]
    pub fn resources(&self) -> ResourceRun {
        self.0.clone()
    }

    /// Extracts prepaid text only from this actual controller's original run.
    ///
    /// Already prepaid completion does not require execution or publication admission.
    ///
    /// # Errors
    /// A different actual controller owns the text reservation.
    pub fn complete_text(
        &self,
        text: super::ResourceText,
    ) -> Result<String, super::ResourceTextError> {
        text.complete(&self.0)
    }

    /// Checks shared whole-run refusal and the original live deadline.
    ///
    /// # Errors
    /// The first recorded failure or expiration of the original deadline.
    pub fn validate_publication(&self) -> Result<(), ResourceRunError> {
        self.0.validate_publication()?;
        if let Some(binding) = self.0.producer_memory() {
            for scope in &binding.ancestors {
                self.0.validate_publication()?;
                scope.facade.validate_publication()?;
            }
        }
        Ok(())
    }

    /// Captures consumed whole-run capacities after completed execution.
    ///
    /// The caller joins producer work before capture and revalidates the run before publication.
    /// This record is not publication authorization.
    ///
    /// # Errors
    /// The first recorded failure or expiration of the original deadline.
    pub fn attestation(&self) -> Result<RunAttestation, ResourceRunError> {
        self.0.capture_attestation()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::admission::memory_scope::MemoryScope;
    use crate::admission::producer_memory_preparation::ProducerMemoryPreparation;
    use crate::admission::run_bound::RunBound;
    use crate::{ResourceBound, ResourceBoundError, ResourceUsage};

    #[derive(Debug, thiserror::Error)]
    #[error("checkpoint stopped")]
    struct Stop;

    fn declarations() -> BoundDeclarations {
        [(ResourceBound::PassMemory, super::super::BoundRole::Identity)]
            .into_iter()
            .collect()
    }

    #[test]
    fn stopped_parent_refuses_before_producer_preparation_and_keeps_siblings() {
        use super::super::ProducerMemoryBindingError;
        use std::cell::Cell;
        let declarations: BoundDeclarations = [(
            ResourceBound::PassMemory,
            super::super::BoundRole::Attestation,
        )]
        .into_iter()
        .collect();
        let bounds = ResourceBounds::builder()
            .pass_memory_bytes(1_000_000)
            .build();
        let parent = ResourceRunOwner::builder()
            .bounds(&bounds)
            .declarations(&declarations)
            .build();
        let run = parent.resources();
        let usage = ResourceUsage::default();
        let sibling = run.reserve_live_memory(&usage, 17).unwrap();
        let before_live = usage.lock().live;
        let before_retained = usage.lock().retained;
        let failure = run.check(ResourceBound::PassMemory, 1_000_001).unwrap_err();
        let calls = Cell::new(0);
        let stopped =
            ResourceRunOwner::new_producer(&bounds, &declarations, &run, &usage, &mut || {
                calls.set(calls.get() + 1);
                Ok::<_, Stop>(())
            });
        assert!(
            matches!(stopped, Err(ProducerMemoryBindingError::Resource(actual)) if actual == failure)
        );
        assert_eq!(calls.get(), 0);
        assert_eq!(usage.lock().live, before_live);
        assert_eq!(usage.lock().retained, before_retained);
        assert_eq!(run.validate_publication(), Err(failure));
        drop(sibling);

        let healthy = ResourceRunOwner::builder()
            .bounds(&bounds)
            .declarations(&declarations)
            .build();
        let healthy_run = healthy.resources();
        let healthy_usage = ResourceUsage::default();
        let sibling = healthy_run.reserve_live_memory(&healthy_usage, 17).unwrap();
        let (child, child_usage) = ResourceRunOwner::new_producer(
            &bounds,
            &declarations,
            &healthy_run,
            &healthy_usage,
            &mut || Ok::<_, Stop>(()),
        )
        .unwrap();
        assert!(child.has_original_parent(&healthy_run, &healthy_usage));
        drop(child_usage);
        drop(child);
        assert_eq!(healthy_usage.lock().live, 17);
        drop(sibling);
        assert_eq!(healthy_usage.lock().live, 0);
    }

    #[test]
    fn producer_workspaces_share_one_original_account_and_release_parent_metadata() {
        let declarations = declarations();
        let mut parent_bounds = ResourceBounds::default();
        parent_bounds.set_limit(ResourceBound::PassMemory, u64::MAX);
        let parent = ResourceRunOwner::builder()
            .bounds(&parent_bounds)
            .declarations(&declarations)
            .build();
        let parent_run = parent.resources();
        let parent_usage = ResourceUsage::default();
        parent_run
            .charge_usage(ResourceBound::PassMemory, &parent_usage, 120)
            .unwrap();
        let live = (ResourceRun::fixed_memory_bytes().unwrap()
            + size_of::<MemoryScope>()
            + size_of::<(ResourceBound, RunBound)>()) as u64;
        let scratch = (size_of::<ProducerMemoryPreparation>()
            + size_of::<Vec<MemoryScope>>()
            + size_of::<Vec<(ResourceBound, RunBound)>>()) as u64;
        let mut child_bounds = ResourceBounds::default();
        child_bounds.set_limit(ResourceBound::PassMemory, live + scratch + 100);
        let (child, child_usage) = ResourceRunOwner::new_producer(
            &child_bounds,
            &declarations,
            &parent_run,
            &parent_usage,
            &mut || Ok::<_, Stop>(()),
        )
        .unwrap();
        assert!(child.has_original_parent(&parent_run, &parent_usage));
        let child_run = child.resources();
        let first = child_run
            .reserve_live_memory(&child_usage, scratch + 50)
            .unwrap();
        let refused = child_run.reserve_live_memory(&child_usage, 51);
        assert!(
            matches!(refused, Err(ResourceRunError::Resource(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory, limit, attempted,
        })) if limit == live + scratch + 100 && attempted == limit + 1)
        );
        drop(first);
        drop(child_usage);
        drop(child_run);
        drop(child);
        assert_eq!(parent_usage.lock().retained, 120);
        assert_eq!(parent_usage.lock().live, 0);
    }

    #[test]
    fn anchored_run_rejects_a_fresh_account_without_changing_live_siblings() {
        let declarations = declarations();
        let mut bounds = ResourceBounds::default();
        bounds.set_limit(ResourceBound::PassMemory, u64::MAX);
        let parent = ResourceRunOwner::builder()
            .bounds(&bounds)
            .declarations(&declarations)
            .build();
        let parent_run = parent.resources();
        let parent_usage = ResourceUsage::default();
        let (producer, usage) = ResourceRunOwner::new_producer(
            &bounds,
            &declarations,
            &parent_run,
            &parent_usage,
            &mut || Ok::<_, Stop>(()),
        )
        .unwrap();
        let run = producer.resources();
        let mut sibling = run.reserve_live_memory(&usage, 40).unwrap();
        let parent_before = parent_usage.lock().live;
        let local_before = run.producer_local().lock().unwrap().live;
        let replacement = ResourceUsage::default();
        assert_eq!(
            run.charge_usage(ResourceBound::PassMemory, &replacement, 20),
            Err(ResourceRunError::MemoryAccountMismatch),
        );
        assert_eq!(parent_usage.lock().live, parent_before);
        assert_eq!(run.producer_local().lock().unwrap().live, local_before);
        assert_eq!(replacement.lock().retained, 0);
        assert!(matches!(
            run.reserve_payload(&replacement, 20),
            Err(ResourceRunError::MemoryAccountMismatch)
        ));
        assert!(matches!(
            run.reserve_payload_bound_up_to(ResourceBound::PassMemory, &replacement, 20),
            Err(ResourceRunError::MemoryAccountMismatch)
        ));
        assert!(matches!(
            run.reserve_live_memory(&replacement, 20),
            Err(ResourceRunError::MemoryAccountMismatch)
        ));
        assert_eq!(
            run.grow_live_memory(&replacement, &mut sibling, 20),
            Err(ResourceRunError::MemoryAccountMismatch)
        );
        assert_eq!(
            run.adopt_live_memory(&replacement, &mut sibling),
            Err(ResourceRunError::MemoryAccountMismatch)
        );
        let (_, other_usage) = ResourceRunOwner::new_producer(
            &bounds,
            &declarations,
            &parent_run,
            &parent_usage,
            &mut || Ok::<_, Stop>(()),
        )
        .unwrap();
        assert_eq!(
            run.charge_usage(ResourceBound::PassMemory, &other_usage, 20),
            Err(ResourceRunError::MemoryAccountMismatch)
        );
        run.charge_usage(ResourceBound::PassMemory, &usage, 20)
            .unwrap();
        assert_eq!(parent_usage.lock().retained, 20);
        assert_eq!(run.producer_local().lock().unwrap().retained, 20);
        assert_eq!(
            producer.validate_publication(),
            Err(ResourceRunError::MemoryAccountMismatch)
        );
        drop(sibling);
    }

    #[test]
    fn anchored_run_admits_direct_workspaces_against_the_shared_account() {
        let declarations = declarations();
        let mut parent_bounds = ResourceBounds::default();
        parent_bounds.set_limit(ResourceBound::PassMemory, u64::MAX);
        let parent = ResourceRunOwner::builder()
            .bounds(&parent_bounds)
            .declarations(&declarations)
            .build();
        let parent_run = parent.resources();
        let parent_usage = ResourceUsage::default();
        let mut child_bounds = ResourceBounds::default();
        child_bounds.set_limit(ResourceBound::PassMemory, 65_536);
        let (producer, _) = ResourceRunOwner::new_producer(
            &child_bounds,
            &declarations,
            &parent_run,
            &parent_usage,
            &mut || Ok::<_, Stop>(()),
        )
        .unwrap();
        let run = producer.resources();
        let metadata = run.producer_local().lock().unwrap().live;
        let first = crate::ScopedMemory::new(&run);
        let second = crate::ScopedMemory::new(&run);
        let sibling = first.reserve(40_000).unwrap();
        assert!(
            matches!(second.reserve(30_000), Err(ResourceRunError::Resource(
            ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: 65_536, attempted }
        )) if attempted == metadata + 70_000)
        );
        assert_eq!(parent_usage.lock().live, metadata + 40_000);
        drop(sibling);
        assert_eq!(parent_usage.lock().live, metadata);
    }

    #[test]
    fn detached_workspace_releases_original_producer_and_parent_on_last_drop() {
        let declarations = declarations();
        let mut bounds = ResourceBounds::default();
        bounds.set_limit(ResourceBound::PassMemory, u64::MAX);
        let parent = ResourceRunOwner::builder()
            .bounds(&bounds)
            .declarations(&declarations)
            .build();
        let parent_run = parent.resources();
        let parent_usage = ResourceUsage::default();
        let (producer, _) = ResourceRunOwner::new_producer(
            &bounds,
            &declarations,
            &parent_run,
            &parent_usage,
            &mut || Ok::<_, Stop>(()),
        )
        .unwrap();
        let run = producer.resources();
        let baseline = parent_usage.lock().live;
        let control =
            super::super::shared_memory_counter::SharedMemoryCounter::allocation_bytes().unwrap();
        let detached = {
            let memory = crate::ScopedMemory::new(&run);
            let mut reservation = memory.reserve(40).unwrap();
            let detached = reservation.detach().unwrap();
            assert_eq!(parent_usage.lock().live, baseline + control + 40);
            detached
        };
        assert_eq!(parent_usage.lock().live, baseline + control + 40);
        std::thread::spawn(move || drop(detached)).join().unwrap();
        assert_eq!(parent_usage.lock().live, baseline);
        drop(run);
        drop(producer);
        assert_eq!(parent_usage.lock().live, 0);
    }

    #[test]
    fn independent_source_grants_release_the_original_producer_and_parent() {
        fn select(slot: &mut Option<super::ResourceRunError>, error: super::ResourceRunError) {
            *slot = Some(error);
        }

        let declarations = declarations();
        let mut bounds = ResourceBounds::default();
        bounds.set_limit(ResourceBound::PassMemory, u64::MAX);
        let parent = ResourceRunOwner::builder()
            .bounds(&bounds)
            .declarations(&declarations)
            .build();
        let parent_run = parent.resources();
        let parent_usage = ResourceUsage::default();
        let (producer, _) = ResourceRunOwner::new_producer(
            &bounds,
            &declarations,
            &parent_run,
            &parent_usage,
            &mut || Ok::<_, Stop>(()),
        )
        .unwrap();
        let run = producer.resources();
        let baseline = parent_usage.lock().live;
        let memory = crate::ScopedMemory::new(&run);
        let mut selected = None;
        let first = memory
            .reserve_source_scratch_with_failure(5, &mut selected, select)
            .unwrap();
        let second = memory
            .reserve_source_scratch_with_failure(5, &mut selected, select)
            .unwrap();
        assert_eq!(parent_usage.lock().live, baseline + 10);
        drop(second);
        assert_eq!(parent_usage.lock().live, baseline + 5);
        drop(first);
        assert_eq!(parent_usage.lock().live, baseline);
        assert!(selected.is_none());
        drop(memory);
        drop(run);
        drop(producer);
        assert_eq!(parent_usage.lock().live, 0);
    }

    #[test]
    fn nested_producer_work_reaches_every_original_account() {
        let declarations = declarations();
        let mut bounds = ResourceBounds::default();
        bounds.set_limit(ResourceBound::PassMemory, u64::MAX);
        let root = ResourceRunOwner::builder()
            .bounds(&bounds)
            .declarations(&declarations)
            .build();
        let root_run = root.resources();
        let root_usage = ResourceUsage::default();
        let (first, first_usage) = ResourceRunOwner::new_producer(
            &bounds,
            &declarations,
            &root_run,
            &root_usage,
            &mut || Ok::<_, Stop>(()),
        )
        .unwrap();
        let first_run = first.resources();
        let (second, second_usage) = ResourceRunOwner::new_producer(
            &bounds,
            &declarations,
            &first_run,
            &first_usage,
            &mut || Ok::<_, Stop>(()),
        )
        .unwrap();
        let second_run = second.resources();
        first_run
            .check_usage(ResourceBound::PassMemory, &second_usage, 1)
            .unwrap();
        let root_before = root_usage.lock().live;
        let first_before = first_run.producer_local().lock().unwrap().live;
        let second_before = second_run.producer_local().lock().unwrap().live;
        let reservation = second_run.reserve_live_memory(&second_usage, 80).unwrap();
        assert_eq!(root_usage.lock().live, root_before + 80);
        assert_eq!(
            first_run.producer_local().lock().unwrap().live,
            first_before + 80
        );
        assert_eq!(
            second_run.producer_local().lock().unwrap().live,
            second_before + 80
        );
        drop(reservation);
        assert_eq!(root_usage.lock().live, root_before);
        drop(second_usage);
        drop(second_run);
        drop(second);
        drop(first_usage);
        drop(first_run);
        drop(first);
        assert_eq!(root_usage.lock().live, 0);
    }

    #[test]
    fn producer_preparation_releases_parent_on_every_checkpoint_stop() {
        let declarations = declarations();
        let mut bounds = ResourceBounds::default();
        bounds.set_limit(ResourceBound::PassMemory, u64::MAX);
        let root = ResourceRunOwner::builder()
            .bounds(&bounds)
            .declarations(&declarations)
            .build();
        let root_run = root.resources();
        let root_usage = ResourceUsage::default();
        let mut checks = 0;
        let (child, usage) = ResourceRunOwner::new_producer(
            &bounds,
            &declarations,
            &root_run,
            &root_usage,
            &mut || {
                checks += 1;
                Ok::<_, Stop>(())
            },
        )
        .unwrap();
        drop(usage);
        drop(child);
        assert_eq!(root_usage.lock().live, 0);
        for stop_at in 1..=checks {
            let mut reached = 0;
            let stopped = ResourceRunOwner::new_producer(
                &bounds,
                &declarations,
                &root_run,
                &root_usage,
                &mut || {
                    reached += 1;
                    if reached == stop_at {
                        Err(Stop)
                    } else {
                        Ok(())
                    }
                },
            );
            assert!(matches!(
                stopped,
                Err(super::super::ProducerMemoryBindingError::Stopped(Stop))
            ));
            assert_eq!(root_usage.lock().live, 0);
        }
    }

    #[test]
    fn producer_binding_preserves_deep_admitted_ancestry() {
        let declarations = declarations();
        let mut bounds = ResourceBounds::default();
        bounds.set_limit(ResourceBound::PassMemory, u64::MAX);
        let root = ResourceRunOwner::builder()
            .bounds(&bounds)
            .declarations(&declarations)
            .build();
        let root_run = root.resources();
        let root_usage = ResourceUsage::default();
        let mut owners = Vec::new();
        let mut usages = Vec::new();
        for _ in 0..5 {
            let parent_run = owners
                .last()
                .map_or_else(|| root_run.clone(), ResourceRunOwner::resources);
            let parent_usage = usages.last().unwrap_or(&root_usage);
            let (owner, usage) = ResourceRunOwner::new_producer(
                &bounds,
                &declarations,
                &parent_run,
                parent_usage,
                &mut || Ok::<_, Stop>(()),
            )
            .unwrap();
            owners.push(owner);
            usages.push(usage);
        }
        let last = owners.last().unwrap().resources();
        let binding = last.producer_memory().unwrap();
        assert_eq!(binding.ancestors.len(), 5);
        let root_before = root_usage.lock().live;
        let reservation = last
            .reserve_live_memory(usages.last().unwrap(), 80)
            .unwrap();
        assert_eq!(root_usage.lock().live, root_before + 80);
        drop(reservation);
        assert_eq!(root_usage.lock().live, root_before);
        drop(last);
        drop(usages);
        drop(owners);
        assert_eq!(root_usage.lock().live, 0);
    }
}
