use std::fmt;
use std::sync::Arc;

use super::ResourceRunError;
use super::resource_run::ResourceRun;
use super::usage_guard::UsageGuard;
use super::usage_root::UsageRoot;

/// Shared cumulative usage without exposing capacity-derived prepaid debits.
#[derive(Clone, Default)]
pub struct ResourceUsage {
    root: Arc<UsageRoot>,
    producer: Option<ResourceRun>,
    root_scope: Option<Arc<super::RootResourceScope>>,
}

impl ResourceUsage {
    pub(super) fn fixed_memory_bytes() -> Option<usize> {
        super::arc_allocation::requested_bytes::<UsageRoot>()
    }

    pub(super) fn with_initial_live(live: u64) -> Self {
        Self {
            root: Arc::new(UsageRoot {
                gate: std::sync::Mutex::new(()),
                state: std::sync::Mutex::new(super::usage_state::UsageState { retained: 0, live }),
            }),
            producer: None,
            root_scope: None,
        }
    }

    pub(super) fn for_producer(parent: &Self, producer: ResourceRun) -> Self {
        Self {
            root: parent.root.clone(),
            producer: Some(producer),
            root_scope: parent.root_scope.clone(),
        }
    }

    pub(super) fn retain_root_scope(mut self, scope: Arc<super::RootResourceScope>) -> Self {
        self.root_scope = Some(scope);
        self
    }

    pub(super) fn downgrade_root(&self) -> std::sync::Weak<UsageRoot> {
        Arc::downgrade(&self.root)
    }

    pub(super) fn producer(&self) -> Option<&ResourceRun> {
        self.producer.as_ref()
    }

    pub(super) fn root(&self) -> &UsageRoot {
        &self.root
    }

    pub(super) fn lock(&self) -> UsageGuard<'_> {
        let gate = self
            .root
            .gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let state = self
            .root
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        UsageGuard { _gate: gate, state }
    }

    pub(super) fn same_account(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.root, &other.root)
            && match (&self.producer, &other.producer) {
                (Some(left), Some(right)) => left.same_run(right),
                (None, None) => true,
                _ => false,
            }
    }

    pub(super) fn validate_requester(
        &self,
        requester: &ResourceRun,
    ) -> Result<(), ResourceRunError> {
        if !requester.root_usage_matches(self) {
            return Err(requester.root_account_refusal(ResourceRunError::MemoryAccountMismatch));
        }
        let Some(requester_binding) = requester.producer_memory() else {
            return Ok(());
        };
        let belongs_to_root = std::ptr::eq(self.root(), requester_binding.parent.root());
        let includes_requester = self.producer().is_some_and(|run| {
            run.same_run(requester)
                || run.producer_memory().is_some_and(|binding| {
                    binding.ancestors.iter().any(|scope| {
                        scope
                            .account
                            .as_ref()
                            .is_some_and(|ancestor| ancestor.same_run(requester))
                    })
                })
        });
        if belongs_to_root && includes_requester {
            Ok(())
        } else {
            Err(requester.refuse(ResourceRunError::MemoryAccountMismatch))
        }
    }

    /// Checks the original producer, immediate facade and inherited deadlines.
    ///
    /// # Errors
    /// The first original refusal, expired deadline or mismatched requester.
    pub fn validate_execution(&self, immediate: &ResourceRun) -> Result<(), ResourceRunError> {
        if let Some(producer) = self.producer() {
            let binding = producer
                .producer_memory()
                .ok_or_else(|| producer.refuse(ResourceRunError::MemoryAccountMismatch))?;
            producer.validate_publication()?;
            self.validate_requester(immediate)?;
            if !producer.same_run(immediate) {
                immediate.validate_publication()?;
            }
            for scope in &binding.ancestors {
                scope.facade.validate_publication()?;
            }
            Ok(())
        } else {
            self.validate_requester(immediate)?;
            Ok(())
        }
    }

    /// Checks the original execution authorities of one composite memory admission.
    ///
    /// # Errors
    /// Original run, enclosing or producer execution refusal.
    pub fn validate_composite_execution(
        &self,
        requester: &ResourceRun,
        enclosing: Option<&ResourceRun>,
        context: Option<&ResourceRun>,
    ) -> Result<(), ResourceRunError> {
        let Some(producer) = self.producer() else {
            if requester.is_root_bound() {
                requester.validate_root_execution()?;
                if let Some(enclosing) = enclosing.filter(|run| !run.same_run(requester)) {
                    enclosing.validate_admission_execution()?;
                }
                if let Some(context) = context.filter(|run| {
                    !run.same_run(requester)
                        && enclosing.is_none_or(|enclosing| !run.same_run(enclosing))
                }) {
                    context.validate_admission_execution()?;
                }
            }
            return Ok(());
        };
        producer.validate_admission_execution()?;
        if let Some(enclosing) = enclosing.filter(|run| !run.same_run(producer)) {
            enclosing.validate_admission_execution()?;
        }
        let binding = producer
            .producer_memory()
            .ok_or_else(|| producer.refuse(ResourceRunError::MemoryAccountMismatch))?;
        if !requester.same_run(producer) && enclosing.is_none_or(|run| !requester.same_run(run)) {
            requester.validate_admission_execution()?;
        }
        if let Some(context) = context.filter(|run| {
            !run.same_run(producer)
                && !run.same_run(requester)
                && enclosing.is_none_or(|enclosing| !run.same_run(enclosing))
        }) {
            context.validate_admission_execution()?;
        }
        for (index, scope) in binding.ancestors.iter().enumerate() {
            let facade = &scope.facade;
            if facade.same_run(producer)
                || facade.same_run(requester)
                || enclosing.is_some_and(|run| facade.same_run(run))
                || context.is_some_and(|run| facade.same_run(run))
                || binding
                    .ancestors
                    .iter()
                    .take(index)
                    .any(|prior| facade.same_run(&prior.facade))
            {
                continue;
            }
            facade.validate_admission_execution()?;
        }
        Ok(())
    }
}

impl fmt::Debug for ResourceUsage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ResourceUsage")
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::ResourceUsage;

    #[test]
    fn account_guard_holds_gate_and_counter_until_release() {
        let usage = ResourceUsage::default();
        let guard = usage.lock();
        assert!(usage.root.gate.try_lock().is_err());
        assert!(usage.root.state.try_lock().is_err());
        drop(guard);
        assert!(usage.root.gate.try_lock().is_ok());
        assert!(usage.root.state.try_lock().is_ok());
    }

    #[test]
    fn root_allocation_accounts_for_its_complete_state() {
        let bytes = ResourceUsage::fixed_memory_bytes().expect("representable account layout");
        assert!(bytes >= size_of::<super::UsageRoot>());
    }
}
