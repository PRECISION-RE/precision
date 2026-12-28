use super::memory_scope::MemoryScope;
use super::producer_memory_binding::ProducerMemoryBinding;
use super::run_bound::RunBound;
use super::{
    BoundDeclarations, LiveMemoryReservation, ProducerMemoryBindingError, ResourceLimit,
    ResourceRun, ResourceRunError, ResourceUsage,
};
use crate::{ResourceBound, ResourceBounds};

/// Admitted private producer metadata awaiting installation into a fresh run.
pub(super) struct ProducerMemoryPreparation {
    pub(super) binding: ProducerMemoryBinding,
    pub(super) bounds: Vec<(ResourceBound, RunBound)>,
    pub(super) live: u64,
    pub(super) overlap: u64,
    pub(super) _scratch: LiveMemoryReservation,
}

impl ProducerMemoryPreparation {
    /// Admits child and parent overlap before descriptor allocation and copying.
    pub(super) fn prepare<E>(
        bounds: &ResourceBounds,
        declarations: &BoundDeclarations,
        parent_run: &ResourceRun,
        parent_usage: &ResourceUsage,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ProducerMemoryBindingError<E>>
    where
        E: std::error::Error + 'static,
    {
        checkpoint().map_err(ProducerMemoryBindingError::Stopped)?;
        let parent_producer = parent_usage.producer();
        let inherited = match parent_producer {
            Some(producer) => Some(
                producer
                    .producer_memory()
                    .ok_or(ProducerMemoryBindingError::ParentUnbound)?,
            ),
            None => None,
        };
        let extra =
            usize::from(parent_producer.is_some_and(|producer| !producer.same_run(parent_run)));
        let count = inherited
            .map_or(0, |binding| binding.ancestors.len())
            .checked_add(1)
            .and_then(|count| count.checked_add(extra))
            .ok_or(ProducerMemoryBindingError::DescriptorLayoutOverflow)?;
        let descriptor_bytes = count
            .checked_mul(size_of::<MemoryScope>())
            .ok_or(ProducerMemoryBindingError::DescriptorLayoutOverflow)?;
        let mut bound_count = 0_usize;
        let mut memory_declared = false;
        for (bound, _) in declarations.iter() {
            checkpoint().map_err(ProducerMemoryBindingError::Stopped)?;
            bound_count = bound_count
                .checked_add(1)
                .ok_or(ProducerMemoryBindingError::DescriptorLayoutOverflow)?;
            memory_declared |= bound == ResourceBound::PassMemory;
        }
        let bound_bytes = bound_count
            .checked_mul(size_of::<(ResourceBound, RunBound)>())
            .ok_or(ProducerMemoryBindingError::DescriptorLayoutOverflow)?;
        let live = ResourceRun::fixed_memory_bytes()
            .and_then(|bytes| bytes.checked_add(descriptor_bytes))
            .and_then(|bytes| bytes.checked_add(bound_bytes))
            .and_then(|bytes| u64::try_from(bytes).ok())
            .ok_or(ProducerMemoryBindingError::DescriptorLayoutOverflow)?;
        let scratch = size_of::<Self>()
            .checked_add(size_of::<Vec<MemoryScope>>())
            .and_then(|bytes| bytes.checked_add(size_of::<Vec<(ResourceBound, RunBound)>>()))
            .and_then(|bytes| u64::try_from(bytes).ok())
            .ok_or(ProducerMemoryBindingError::DescriptorLayoutOverflow)?;
        let overlap = live
            .checked_add(scratch)
            .ok_or(ProducerMemoryBindingError::DescriptorLayoutOverflow)?;
        if !memory_declared {
            return Err(ProducerMemoryBindingError::Resource(
                ResourceRunError::Undeclared {
                    bound: ResourceBound::PassMemory,
                },
            ));
        }
        bounds
            .check(ResourceBound::PassMemory, overlap)
            .map_err(ResourceRunError::from)
            .map_err(ProducerMemoryBindingError::Resource)?;
        let metadata = parent_run
            .reserve_live_memory(parent_usage, live)
            .map_err(ProducerMemoryBindingError::Resource)?;
        let scratch = parent_run
            .reserve_live_memory(parent_usage, scratch)
            .map_err(ProducerMemoryBindingError::Resource)?;
        let mut ancestors = Vec::new();
        ancestors
            .try_reserve_exact(count)
            .map_err(ProducerMemoryBindingError::Allocation)?;
        let mut run_bounds = Vec::new();
        run_bounds
            .try_reserve_exact(bound_count)
            .map_err(ProducerMemoryBindingError::Allocation)?;
        for (bound, role) in declarations.iter() {
            checkpoint().map_err(ProducerMemoryBindingError::Stopped)?;
            run_bounds.push((
                bound,
                RunBound::builder()
                    .role(role)
                    .limit(ResourceLimit::new(bounds.limit(bound)))
                    .build(),
            ));
        }
        list_ancestors(
            &mut ancestors,
            parent_producer,
            parent_run,
            inherited,
            checkpoint,
        )?;
        Ok(Self {
            binding: ProducerMemoryBinding {
                parent: parent_usage.clone(),
                ancestors,
                _metadata: metadata,
            },
            bounds: run_bounds,
            live,
            overlap,
            _scratch: scratch,
        })
    }
}

/// Lists the scopes a producer run lives in: its parent's, the parent's producer when it is another run, then
/// the scopes that one inherited.
fn list_ancestors<E: std::error::Error + 'static>(
    ancestors: &mut Vec<MemoryScope>,
    parent_producer: Option<&ResourceRun>,
    parent_run: &ResourceRun,
    inherited: Option<&ProducerMemoryBinding>,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<(), ProducerMemoryBindingError<E>> {
    checkpoint().map_err(ProducerMemoryBindingError::Stopped)?;
    ancestors.push(MemoryScope {
        account: parent_producer.cloned(),
        facade: parent_run.clone(),
    });
    if let Some(producer) = parent_producer
        && !producer.same_run(parent_run)
    {
        checkpoint().map_err(ProducerMemoryBindingError::Stopped)?;
        ancestors.push(MemoryScope {
            account: Some(producer.clone()),
            facade: producer.clone(),
        });
    }
    if let Some(inherited) = inherited {
        for scope in &inherited.ancestors {
            checkpoint().map_err(ProducerMemoryBindingError::Stopped)?;
            ancestors.push(scope.clone());
        }
    }
    Ok(())
}
