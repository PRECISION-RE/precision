use std::fmt;

use precision_resource_bounds::{
    LiveMemoryReservation, ResourceBound, ResourceRun, ResourceRunError, ResourceUsage,
};

use super::cancellation::Cancellation;
use super::error::PassStop;
use precision_clock::Deadline;

/// Checked resource admission and cooperative checkpoints available to a producer.
///
/// Whole-run capacities are unavailable through the context.
///
/// ```compile_fail
/// fn producer(context: &precision_pass_host::PassContext) {
///     let _ = context.bounds().limit(precision_resource_bounds::ResourceBound::PassMemory);
/// }
/// ```
///
/// ```compile_fail
/// fn producer(context: &precision_pass_host::PassContext) {
///     let _ = context.deadline().budget();
/// }
/// ```
#[derive(Clone)]
pub struct PassContext {
    resources: ResourceRun,
    deadline: Deadline,
    entries: ResourceUsage,
    memory: ResourceUsage,
    deadline_admission: Result<(), ResourceRunError>,
}

impl fmt::Debug for PassContext {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PassContext")
            .finish_non_exhaustive()
    }
}

#[bon::bon]
impl PassContext {
    /// Binds the original root accounts to their original deadline.
    #[must_use]
    #[expect(
        clippy::needless_pass_by_value,
        reason = "a caller hands over its share of the root"
    )]
    pub fn from_root(
        root: std::sync::Arc<precision_resource_bounds::RootResourceScope>,
        deadline: Deadline,
    ) -> Self {
        let resources = root.owner().resources();
        let deadline_admission = resources.bind_deadline(&deadline);
        Self {
            resources,
            deadline,
            entries: root.entries(),
            memory: root.memory(),
            deadline_admission,
        }
    }

    /// Creates a producer under this context's original memory and deadline authority.
    ///
    /// # Errors
    /// Original checkpoint, declaration, admission or descriptor allocation refusal.
    pub fn producer_scope(
        &self,
        bounds: &precision_resource_bounds::ResourceBounds,
        declarations: &precision_resource_bounds::BoundDeclarations,
    ) -> Result<
        (precision_resource_bounds::ResourceRunOwner, Self),
        precision_resource_bounds::ProducerMemoryBindingError<PassStop>,
    > {
        let (owner, memory) = precision_resource_bounds::ResourceRunOwner::new_producer(
            bounds,
            declarations,
            &self.resources,
            &self.memory,
            &mut || self.checkpoint(),
        )
        .map_err(|cause| match cause {
            precision_resource_bounds::ProducerMemoryBindingError::Resource(
                ResourceRunError::Stopped {
                    bound: ResourceBound::PassTimeBudget,
                },
            ) => precision_resource_bounds::ProducerMemoryBindingError::Stopped(
                PassStop::DeadlineReached,
            ),
            other => other,
        })?;
        let resources = owner.resources();
        let deadline = self.deadline.with_budget(bounds.pass_time_budget());
        let deadline_admission = resources.bind_deadline(&deadline);
        Ok((
            owner,
            Self {
                resources,
                deadline,
                entries: self.entries.clone(),
                memory,
                deadline_admission,
            },
        ))
    }

    /// Whether this context retains the owner's original producer memory.
    #[must_use]
    pub fn owns_producer_memory(
        &self,
        owner: &precision_resource_bounds::ResourceRunOwner,
    ) -> bool {
        owner.owns_producer_memory(&self.memory)
    }

    /// Validates this context as the owner's original producer account.
    ///
    /// # Errors
    /// The context does not own the producer's original memory authority.
    pub fn validate_producer_memory_of(
        &self,
        owner: &precision_resource_bounds::ResourceRunOwner,
    ) -> Result<(), ResourceRunError> {
        owner.validate_producer_memory(&self.memory)
    }

    /// Validates this context as the owner's original parent authority.
    ///
    /// # Errors
    /// This context does not retain the owner's original parent.
    pub fn validate_original_parent_of(
        &self,
        owner: &precision_resource_bounds::ResourceRunOwner,
    ) -> Result<(), ResourceRunError> {
        owner.validate_original_parent(&self.resources, &self.memory)
    }

    /// Runs under the shared checked resources until the private deadline.
    #[must_use]
    #[builder]
    pub fn new(resources: ResourceRun, deadline: Deadline) -> Self {
        let deadline_admission = resources.bind_deadline(&deadline);
        Self {
            resources,
            deadline,
            entries: ResourceUsage::default(),
            memory: ResourceUsage::default(),
            deadline_admission,
        }
    }

    /// Declared resource admission shared with the run's trusted owner.
    #[must_use]
    pub const fn resources(&self) -> &ResourceRun {
        &self.resources
    }

    /// Shares cumulative usage and the original deadline with another checked execution scope.
    #[must_use]
    pub fn with_resources(&self, resources: ResourceRun) -> Self {
        let deadline_admission = resources.bind_deadline(&self.deadline);
        Self {
            resources,
            deadline: self.deadline.clone(),
            entries: self.entries.clone(),
            memory: self.memory.clone(),
            deadline_admission,
        }
    }

    pub(crate) const fn entry_usage(&self) -> &ResourceUsage {
        &self.entries
    }

    pub(crate) const fn memory_usage(&self) -> &ResourceUsage {
        &self.memory
    }

    /// Admits temporary bytes alongside this pass's retained payload.
    ///
    /// # Errors
    /// Original cumulative memory or declaration refusal.
    pub fn check_memory_overlap(&self, bytes: u64) -> Result<(), ResourceRunError> {
        self.resources
            .check_usage(ResourceBound::PassMemory, &self.memory, bytes)
    }

    /// Admits live memory through every facade over this shared pass account.
    ///
    /// # Errors
    /// Original facade or account refusal.
    pub fn admit_composite_live_memory(
        &self,
        producer: &ResourceRun,
        enclosing: Option<&ResourceRun>,
        registration: &mut Option<LiveMemoryReservation>,
        additional: u64,
    ) -> Result<(), ResourceRunError> {
        producer.admit_composite_live_memory(
            &self.memory,
            enclosing,
            Some(&self.resources),
            registration,
            additional,
        )
    }

    /// Adopts a composite reservation into this pass account.
    ///
    /// # Errors
    /// Original facade or account refusal.
    pub fn adopt_composite_live_memory(
        &self,
        producer: &ResourceRun,
        enclosing: Option<&ResourceRun>,
        registration: &mut LiveMemoryReservation,
    ) -> Result<(), ResourceRunError> {
        producer.adopt_composite_live_memory(
            &self.memory,
            enclosing,
            Some(&self.resources),
            registration,
        )
    }

    pub(super) const fn deadline(&self) -> &Deadline {
        &self.deadline
    }

    /// The point where the pass observes its deadline and the cancellation of its call.
    ///
    /// # Errors
    ///
    /// A cancelled call, a spent time budget or an undeclared deadline resource.
    pub fn checkpoint(&self) -> Result<(), PassStop> {
        Cancellation::checkpoint().map_err(PassStop::failed)?;
        self.memory.validate_execution(&self.resources)?;
        self.deadline_admission.map_err(PassStop::from)?;
        self.resources.check(ResourceBound::PassTimeBudget, 0)?;
        if self.deadline.reached() {
            return self
                .resources
                .stop(ResourceBound::PassTimeBudget)
                .map_err(PassStop::from);
        }
        Ok(())
    }

    /// Accepts `attempted` when it stays within `bound`.
    ///
    /// # Errors
    ///
    /// The original numeric refusal or an undeclared resource access.
    pub fn check_bound(&self, bound: ResourceBound, attempted: u64) -> Result<(), PassStop> {
        self.resources
            .check(bound, attempted)
            .map_err(PassStop::from)
    }

    pub(super) fn validate_completion(&self) -> Result<(), PassStop> {
        self.checkpoint()?;
        self.resources
            .validate_publication()
            .map_err(PassStop::from)
    }
}

#[cfg(test)]
mod root_tests {
    use std::sync::Arc;

    use precision_resource_bounds::{
        BoundDeclarations, BoundRole, ResourceBound, ResourceBounds, RootResourceScope,
    };

    use super::{Deadline, PassContext};

    #[test]
    fn cloned_context_keeps_its_original_root_alive() {
        let bounds = ResourceBounds::default();
        let declarations: BoundDeclarations = [
            (ResourceBound::PassMemory, BoundRole::Attestation),
            (ResourceBound::PassTimeBudget, BoundRole::Attestation),
        ]
        .into_iter()
        .collect();
        let (root, frame, scratch) =
            RootResourceScope::new(&bounds, &declarations, size_of::<PassContext>(), 0).unwrap();
        drop(scratch);
        let weak = Arc::downgrade(&root);
        let context =
            PassContext::from_root(root, Deadline::starting_now(bounds.pass_time_budget()));
        let clone = context.clone();
        drop(context);
        assert!(weak.upgrade().is_some());
        clone.checkpoint().unwrap();
        drop(frame);
        drop(clone);
        assert!(weak.upgrade().is_none());
    }
}
