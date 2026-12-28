use std::fmt;
use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock, Weak};

use precision_clock::Deadline;

use crate::{ResourceBound, ResourceBoundError, ResourceBounds};

use super::run_bound::RunBound;
use super::{
    BoundDeclarations, BoundRole, IdentityBoundRefusal, IdentityBounds, ItemBoundError,
    ResourceLimit, ResourceReservation, ResourceRunError, ResourceUsage, RunAttestation,
};

/// Declared admission and an absorbing whole-run refusal shared by every clone.
///
/// A producer handle cannot inspect whole-run capacities.
///
/// ```compile_fail
/// fn producer(resources: &precision_resource_bounds::ResourceRun) {
///     let _ = resources.attestation();
/// }
/// ```
#[derive(Clone)]
pub struct ResourceRun(Arc<RunState>);

impl fmt::Debug for ResourceRun {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ResourceRun")
            .finish_non_exhaustive()
    }
}

#[derive(Debug, bon::Builder)]
pub(super) struct RunState {
    bounds: Vec<(ResourceBound, RunBound)>,
    #[builder(default)]
    refusal: OnceLock<ResourceRunError>,
    #[builder(default)]
    deadline: OnceLock<Deadline>,
    #[builder(default)]
    producer_memory: OnceLock<super::producer_memory_binding::ProducerMemoryBinding>,
    #[builder(default)]
    producer_local: std::sync::Mutex<super::usage_state::UsageState>,
    #[builder(default)]
    root_scope: OnceLock<Weak<super::RootResourceScope>>,
    #[builder(default)]
    root_usage: OnceLock<Weak<super::usage_root::UsageRoot>>,
    #[builder(default)]
    root_entries: OnceLock<Weak<super::usage_root::UsageRoot>>,
}

impl ResourceRun {
    pub(super) fn from_prepared(bounds: Vec<(ResourceBound, RunBound)>) -> Self {
        Self(Arc::new(RunState::builder().bounds(bounds).build()))
    }

    pub(super) fn fixed_memory_bytes() -> Option<usize> {
        super::arc_allocation::requested_bytes::<RunState>()
    }

    pub(super) fn bind_root_scope(
        &self,
        scope: &Arc<super::RootResourceScope>,
        usage: &ResourceUsage,
        entries: &ResourceUsage,
    ) {
        assert!(self.0.root_scope.set(Arc::downgrade(scope)).is_ok());
        assert!(self.0.root_usage.set(usage.downgrade_root()).is_ok());
        assert!(self.0.root_entries.set(entries.downgrade_root()).is_ok());
    }

    pub(super) fn root_usage_matches(&self, usage: &ResourceUsage) -> bool {
        self.0
            .root_usage
            .get()
            .is_none_or(|root| root.ptr_eq(&usage.downgrade_root()))
    }

    pub(super) fn root_account_refusal(&self, error: ResourceRunError) -> ResourceRunError {
        if let Err(first) = self.validate_publication() {
            return first;
        }
        *self.0.refusal.get_or_init(|| error)
    }

    pub(super) fn validate_root_execution(&self) -> Result<(), ResourceRunError> {
        if self.0.root_scope.get().is_some() {
            self.validate_publication()?;
        }
        Ok(())
    }

    pub(super) fn validate_admission_deadline(&self) -> Result<(), ResourceRunError> {
        if self.0.deadline.get().is_some_and(Deadline::reached) {
            self.stop(ResourceBound::PassTimeBudget)?;
        }
        Ok(())
    }

    pub(super) fn validate_admission_execution(&self) -> Result<(), ResourceRunError> {
        if self.is_root_bound() {
            self.validate_root_execution()
        } else {
            self.validate_admission_deadline()
        }
    }

    pub(super) fn is_root_bound(&self) -> bool {
        self.0.root_scope.get().is_some()
    }

    pub(super) fn account_mismatch(&self) -> ResourceRunError {
        if self.0.root_scope.get().is_some() {
            self.root_account_refusal(ResourceRunError::MemoryAccountMismatch)
        } else {
            self.refuse(ResourceRunError::MemoryAccountMismatch)
        }
    }

    fn validate_root_entries(
        &self,
        bound: ResourceBound,
        usage: &ResourceUsage,
    ) -> Result<(), ResourceRunError> {
        if bound == ResourceBound::EntryCount
            && self
                .0
                .root_entries
                .get()
                .is_some_and(|root| !root.ptr_eq(&usage.downgrade_root()))
        {
            return Err(self.root_account_refusal(ResourceRunError::EntryAccountMismatch));
        }
        Ok(())
    }

    pub(super) fn root_memory(&self) -> Result<Option<ResourceUsage>, ResourceRunError> {
        let Some(root) = self.0.root_scope.get() else {
            return Ok(None);
        };
        let root = root
            .upgrade()
            .ok_or_else(|| self.root_account_refusal(ResourceRunError::MemoryAccountMismatch))?;
        Ok(Some(root.memory()))
    }

    pub(super) fn install_producer_memory(
        &self,
        binding: super::producer_memory_binding::ProducerMemoryBinding,
        live: u64,
    ) -> Result<(), super::producer_memory_binding::ProducerMemoryBinding> {
        let mut local = self
            .0
            .producer_local
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.0.producer_memory.get().is_some() {
            return Err(binding);
        }
        local.live = live;
        match self.0.producer_memory.set(binding) {
            Ok(()) => Ok(()),
            Err(binding) => {
                local.live = 0;
                Err(binding)
            }
        }
    }

    pub(super) fn producer_local(&self) -> &std::sync::Mutex<super::usage_state::UsageState> {
        &self.0.producer_local
    }
    pub(super) fn producer_memory(
        &self,
    ) -> Option<&super::producer_memory_binding::ProducerMemoryBinding> {
        self.0.producer_memory.get()
    }

    pub(super) fn same_run(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub(super) fn new(bounds: &ResourceBounds, declarations: &BoundDeclarations) -> Self {
        let bounds = declarations
            .iter()
            .map(|(bound, role)| {
                (
                    bound,
                    RunBound::builder()
                        .role(role)
                        .limit(ResourceLimit::new(bounds.limit(bound)))
                        .build(),
                )
            })
            .collect();
        Self::from_prepared(bounds)
    }

    /// Capacities whose reach may change content, including currently untaken paths.
    #[must_use]
    pub fn identity_bounds(&self) -> IdentityBounds {
        IdentityBounds::new(self.0.bounds.iter().filter_map(|(bound, declared)| {
            (declared.role == BoundRole::Identity).then_some((*bound, declared.limit))
        }))
    }

    /// Complete declared roles without capacities or consumption observations.
    #[must_use]
    pub fn declarations(&self) -> BoundDeclarations {
        self.0
            .bounds
            .iter()
            .map(|(bound, declared)| (*bound, declared.role))
            .collect()
    }

    /// Checks usage without exposing a whole-run capacity to the producer.
    ///
    /// # Errors
    /// An undeclared read or exact resource refusal; whole-run failures remain recorded.
    pub fn check(&self, bound: ResourceBound, attempted: u64) -> Result<(), ResourceRunError> {
        let declared = self.consume(bound)?;
        self.admit(declared, bound.check(declared.limit.value(), attempted))
    }

    /// Adds usage with exact overflow and capacity admission.
    ///
    /// # Errors
    /// An undeclared read, arithmetic overflow or exceeded capacity.
    pub fn checked_total(
        &self,
        bound: ResourceBound,
        current: u64,
        additional: u64,
    ) -> Result<u64, ResourceRunError> {
        let declared = self.consume(bound)?;
        self.admit(
            declared,
            bound.checked_total(declared.limit.value(), current, additional),
        )
    }

    /// Records a numeric refusal detected by allocation or representation arithmetic.
    ///
    /// Undeclared resources refuse the run; whole-run numeric causes remain absorbing.
    pub fn resource_refusal(&self, cause: ResourceBoundError) -> ResourceRunError {
        let bound = match cause {
            ResourceBoundError::LimitReached { bound, .. }
            | ResourceBoundError::AccountingOverflow { bound, .. }
            | ResourceBoundError::MultiplicationOverflow { bound, .. }
            | ResourceBoundError::RepresentationOverflow { bound, .. } => bound,
        };
        match self.consume(bound) {
            Ok(declared) => self.numeric_refusal(declared, cause),
            Err(error) => error,
        }
    }

    /// Binds a trusted external guard without exposing an admitting configured capacity.
    ///
    /// # Errors
    /// Undeclared resource or permanently recorded capacity mismatch.
    pub fn require_time_budget(
        &self,
        supplied: std::time::Duration,
    ) -> Result<(), ResourceRunError> {
        let declared = self.consume(ResourceBound::PassTimeBudget)?;
        let configured = std::time::Duration::from_millis(declared.limit.value());
        if configured != supplied {
            return Err(self.refuse(ResourceRunError::TimeBudgetMismatch {
                configured,
                supplied,
            }));
        }
        Ok(())
    }

    /// Retains the original live deadline across every execution and publication handle.
    ///
    /// # Errors
    /// Undeclared time, configured duration mismatch or another deadline origin already bound.
    pub fn bind_deadline(&self, deadline: &Deadline) -> Result<(), ResourceRunError> {
        self.require_time_budget(deadline.budget())?;
        let original = self.0.deadline.get_or_init(|| deadline.clone());
        if !original.has_same_origin_as(deadline) {
            return Err(self.refuse(ResourceRunError::DeadlineOriginMismatch));
        }
        Ok(())
    }

    /// Verifies complete producer reach declarations without consuming untaken sites.
    ///
    /// # Errors
    /// Undeclared reach site or a required identity role absent from this run.
    pub fn require_declarations(
        &self,
        required: &BoundDeclarations,
    ) -> Result<(), ResourceRunError> {
        for (bound, role) in required.iter() {
            let declared = self
                .declared(bound)
                .ok_or_else(|| self.refuse(ResourceRunError::Undeclared { bound }))?;
            if role == BoundRole::Identity && declared.role != BoundRole::Identity {
                return Err(self.refuse(ResourceRunError::IdentityRequired { bound }));
            }
        }
        Ok(())
    }

    /// Admits extra usage against an opaque cumulative debit without changing it.
    ///
    /// # Errors
    /// Original accounting, capacity or declaration refusal.
    pub fn check_usage(
        &self,
        bound: ResourceBound,
        usage: &ResourceUsage,
        additional: u64,
    ) -> Result<(), ResourceRunError> {
        self.validate_root_entries(bound, usage)?;
        if bound == ResourceBound::PassMemory {
            return super::memory_transaction::transact(
                usage,
                self,
                None,
                None,
                super::memory_change::MemoryChange::Check { additional },
            );
        }
        let state = usage.lock();
        let live = if bound == ResourceBound::PassMemory {
            state.live
        } else {
            0
        };
        let current = self.checked_total(bound, state.retained, live)?;
        self.checked_total(bound, current, additional).map(|_| ())
    }

    /// Atomically charges shared opaque usage before the guarded allocation or insertion.
    ///
    /// # Errors
    /// Original accounting, capacity or declaration refusal.
    pub fn charge_usage(
        &self,
        bound: ResourceBound,
        usage: &ResourceUsage,
        additional: u64,
    ) -> Result<(), ResourceRunError> {
        self.validate_root_entries(bound, usage)?;
        if bound == ResourceBound::PassMemory {
            return super::memory_transaction::transact(
                usage,
                self,
                None,
                None,
                super::memory_change::MemoryChange::Retain { additional },
            );
        }
        let mut state = usage.lock();
        let live = if bound == ResourceBound::PassMemory {
            state.live
        } else {
            0
        };
        let total = self.checked_total(bound, state.retained, live)?;
        self.checked_total(bound, total, additional)?;
        state.retained = self.checked_total(bound, state.retained, additional)?;
        Ok(())
    }

    /// Registers releasable storage against the same cumulative memory account.
    ///
    /// # Errors
    /// Original declaration, arithmetic or cumulative memory refusal.
    pub fn reserve_live_memory(
        &self,
        usage: &ResourceUsage,
        bytes: u64,
    ) -> Result<super::LiveMemoryReservation, ResourceRunError> {
        let mut reservation =
            super::LiveMemoryReservation::new(self.clone(), None, None, usage.clone());
        reservation.grow(bytes)?;
        Ok(reservation)
    }

    /// Extends a live reservation owned by this run and memory account.
    ///
    /// # Errors
    /// Account mismatch or original memory admission refusal.
    pub fn grow_live_memory(
        &self,
        usage: &ResourceUsage,
        reservation: &mut super::LiveMemoryReservation,
        additional: u64,
    ) -> Result<(), ResourceRunError> {
        if !reservation.belongs_to(self, usage) {
            return Err(self.account_mismatch());
        }
        reservation.grow(additional)
    }

    /// Adopts one registered live reservation into its original account.
    ///
    /// # Errors
    /// Account mismatch or original cumulative memory refusal.
    pub fn adopt_live_memory(
        &self,
        usage: &ResourceUsage,
        reservation: &mut super::LiveMemoryReservation,
    ) -> Result<(), ResourceRunError> {
        if !reservation.belongs_to(self, usage) {
            return Err(self.account_mismatch());
        }
        reservation.adopt()
    }

    /// Checks prospective live memory against every facade over the account.
    ///
    /// # Errors
    /// Original facade or cumulative memory refusal.
    pub fn check_composite_live_memory(
        &self,
        usage: &ResourceUsage,
        enclosing: Option<&ResourceRun>,
        additional: u64,
    ) -> Result<(), ResourceRunError> {
        super::memory_transaction::transact(
            usage,
            self,
            enclosing,
            None,
            super::memory_change::MemoryChange::Check { additional },
        )
    }

    /// Admits live memory against every facade over one shared account.
    ///
    /// # Errors
    /// Account mismatch or original facade memory refusal.
    pub fn admit_composite_live_memory(
        &self,
        usage: &ResourceUsage,
        enclosing: Option<&ResourceRun>,
        context: Option<&ResourceRun>,
        registration: &mut Option<super::LiveMemoryReservation>,
        additional: u64,
    ) -> Result<(), ResourceRunError> {
        if let Some(reservation) = registration {
            if !reservation.belongs_to_composite(self, enclosing, context, usage) {
                return Err(self.account_mismatch());
            }
            reservation.grow(additional)
        } else {
            let mut reservation = super::LiveMemoryReservation::new(
                self.clone(),
                enclosing.cloned(),
                context.cloned(),
                usage.clone(),
            );
            reservation.grow(additional)?;
            *registration = Some(reservation);
            Ok(())
        }
    }

    /// Adopts a composite reservation into its original shared account.
    ///
    /// # Errors
    /// Account mismatch or original facade memory refusal.
    pub fn adopt_composite_live_memory(
        &self,
        usage: &ResourceUsage,
        enclosing: Option<&ResourceRun>,
        context: Option<&ResourceRun>,
        registration: &mut super::LiveMemoryReservation,
    ) -> Result<(), ResourceRunError> {
        if !registration.belongs_to_composite(self, enclosing, context, usage) {
            return Err(self.account_mismatch());
        }
        registration.adopt()
    }

    /// Prepares final diagnosis retention through the actual run and all of its memory authorities.
    ///
    /// # Errors
    /// An original execution, account identity or cumulative memory refusal.
    pub fn prepare_registered_diagnostic_retention(
        &self,
        usage: &ResourceUsage,
        enclosing: Option<&ResourceRun>,
        context: Option<&ResourceRun>,
        reservations: super::DiagnosticReservations<'_, '_>,
        resume: &mut super::DiagnosticContinuation<'_>,
    ) -> Result<(), ResourceRunError> {
        reservations.continue_registered(self, usage, enclosing, context, resume)
    }

    /// Prepays a known byte capacity without refund on drop.
    ///
    /// # Errors
    /// Original cumulative memory or declaration refusal.
    pub fn reserve_payload(
        &self,
        memory: &ResourceUsage,
        bytes: u64,
    ) -> Result<ResourceReservation, ResourceRunError> {
        self.charge_usage(ResourceBound::PassMemory, memory, bytes)?;
        Ok(ResourceReservation::builder()
            .bound(ResourceBound::PassMemory)
            .resources(self.clone())
            .capacity(bytes)
            .build())
    }

    /// Prepays a complete configured byte capacity without exposing its value or debit.
    ///
    /// # Errors
    /// Undeclared resource, non-byte unit or cumulative memory admission refusal.
    pub fn reserve_payload_bound(
        &self,
        bound: ResourceBound,
        memory: &ResourceUsage,
    ) -> Result<ResourceReservation, ResourceRunError> {
        self.reserve_payload_bound_up_to(bound, memory, u64::MAX)
    }

    /// Prepays at most a proven byte maximum within the original opaque declared capacity.
    ///
    /// # Errors
    /// Original declaration, unit or cumulative memory refusal.
    pub fn reserve_payload_bound_up_to(
        &self,
        bound: ResourceBound,
        memory: &ResourceUsage,
        maximum: u64,
    ) -> Result<ResourceReservation, ResourceRunError> {
        let declared = self.consume(bound)?;
        if bound.unit() != crate::BoundUnit::Bytes {
            return Err(self.refuse(ResourceRunError::PayloadUnitRequired { bound }));
        }
        let capacity = declared.limit.value().min(maximum);
        self.charge_usage(ResourceBound::PassMemory, memory, capacity)?;
        Ok(ResourceReservation::builder()
            .bound(bound)
            .resources(self.clone())
            .capacity(capacity)
            .build())
    }

    /// Reads a capacity that contributes to the identity of the result.
    ///
    /// # Errors
    /// An absent declaration or a request for a whole-run capacity refuses publication.
    pub fn identity_limit(&self, bound: ResourceBound) -> Result<ResourceLimit, ResourceRunError> {
        Ok(self.consume_identity(bound)?.limit)
    }

    /// Admits a per-item check only through the identity declaration.
    ///
    /// # Errors
    /// A typed per-item refusal, undeclared resource or whole-run role mismatch.
    pub fn check_item(&self, bound: ResourceBound, attempted: u64) -> Result<(), ItemBoundError> {
        let declared = self.consume_identity(bound)?;
        bound
            .check(declared.limit.value(), attempted)
            .map_err(IdentityBoundRefusal::new)
            .map_err(ItemBoundError::from)
    }

    /// Adds per-item usage under a declared identity capacity.
    ///
    /// # Errors
    /// An exact per-item overflow or capacity refusal, or invalid run declaration.
    pub fn checked_item_total(
        &self,
        bound: ResourceBound,
        current: u64,
        additional: u64,
    ) -> Result<u64, ItemBoundError> {
        let declared = self.consume_identity(bound)?;
        bound
            .checked_total(declared.limit.value(), current, additional)
            .map_err(IdentityBoundRefusal::new)
            .map_err(ItemBoundError::from)
    }

    /// Records a whole-run stop observed outside numeric admission, including a deadline.
    ///
    /// # Errors
    /// Always returns the declared stop or an undeclared-resource refusal.
    pub fn stop(&self, bound: ResourceBound) -> Result<(), ResourceRunError> {
        self.consume(bound)?;
        Err(self.refuse(ResourceRunError::Stopped { bound }))
    }

    /// Checks shared whole-run refusal and the original live deadline.
    ///
    /// # Errors
    /// The first recorded failure or expiration of the original deadline.
    pub fn validate_publication(&self) -> Result<(), ResourceRunError> {
        if let Some(cause) = self.0.refusal.get() {
            return Err(*cause);
        }
        if self.0.deadline.get().is_some_and(Deadline::reached) {
            return self.stop(ResourceBound::PassTimeBudget);
        }
        Ok(())
    }

    pub(super) fn capture_attestation(&self) -> Result<RunAttestation, ResourceRunError> {
        self.validate_publication()?;
        Ok(RunAttestation::new(self.0.bounds.iter().filter_map(
            |(bound, declared)| {
                (declared.role == BoundRole::Attestation
                    && declared.consumed.load(Ordering::SeqCst))
                .then_some((*bound, declared.limit))
            },
        )))
    }

    fn consume(&self, bound: ResourceBound) -> Result<&RunBound, ResourceRunError> {
        let declared = self
            .declared(bound)
            .ok_or_else(|| self.refuse(ResourceRunError::Undeclared { bound }))?;
        declared.consumed.store(true, Ordering::SeqCst);
        Ok(declared)
    }

    fn declared(&self, bound: ResourceBound) -> Option<&RunBound> {
        self.0
            .bounds
            .binary_search_by_key(&bound, |(candidate, _)| *candidate)
            .ok()
            .and_then(|index| self.0.bounds.get(index).map(|(_, declared)| declared))
    }

    fn consume_identity(&self, bound: ResourceBound) -> Result<&RunBound, ResourceRunError> {
        let declared = self.consume(bound)?;
        if declared.role != BoundRole::Identity {
            return Err(self.refuse(ResourceRunError::IdentityRequired { bound }));
        }
        Ok(declared)
    }

    fn admit<T>(
        &self,
        declared: &RunBound,
        admitted: Result<T, ResourceBoundError>,
    ) -> Result<T, ResourceRunError> {
        admitted.map_err(|cause| self.numeric_refusal(declared, cause))
    }

    fn numeric_refusal(&self, declared: &RunBound, cause: ResourceBoundError) -> ResourceRunError {
        let error = ResourceRunError::from(cause);
        if declared.role == BoundRole::Attestation {
            self.refuse(error);
        }
        error
    }

    pub(super) fn refuse(&self, error: ResourceRunError) -> ResourceRunError {
        self.0.refusal.get_or_init(|| error);
        error
    }
}
