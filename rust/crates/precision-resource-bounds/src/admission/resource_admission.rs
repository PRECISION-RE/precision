use crate::{
    LiveMemoryReservation, ResourceBound, ResourceBoundError, ResourceBounds, ResourceRun,
    ResourceRunError, ScopedMemoryRegistration,
};

/// Numeric admission shared by trusted configuration and checked producer capabilities.
pub trait ResourceAdmission {
    /// Original typed numeric or checked-run refusal.
    type Error: std::error::Error + Send + Sync + 'static;

    /// Storage required by an outstanding scoped reservation from this provider.
    type Registration: ScopedMemoryRegistration;

    /// Preserves a numeric refusal detected before allocation or representation.
    ///
    /// Checked-run owners retain their declaration and first whole-run cause.
    fn resource_refusal(&self, cause: ResourceBoundError) -> Self::Error;

    /// Admits a quantity before consuming the guarded resource.
    ///
    /// # Errors
    /// Original resource or declaration refusal.
    fn check(&self, bound: ResourceBound, attempted: u64) -> Result<(), Self::Error>;

    /// Applies an absolute pass-memory ceiling to one borrowed storage extent.
    ///
    /// This check does not admit an allocation. Accounts that only govern live
    /// scratch return `None` and still admit each actual scratch reservation.
    ///
    /// # Errors
    /// The configured extent refusal when this account supplies a ceiling.
    fn check_pass_memory_extent(&self, _extent: u64) -> Option<Result<(), Self::Error>> {
        None
    }

    /// Admits exact cumulative accounting without clamping overflow.
    ///
    /// # Errors
    /// Original accounting, resource or declaration refusal.
    fn checked_total(
        &self,
        bound: ResourceBound,
        current: u64,
        additional: u64,
    ) -> Result<u64, Self::Error>;

    /// Admits live scratch and optionally registers it in a shared cumulative account.
    ///
    /// # Errors
    /// Original local or shared memory refusal.
    fn admit_live_memory(
        &self,
        current: u64,
        additional: u64,
        _registration: &mut Self::Registration,
    ) -> Result<(), Self::Error> {
        self.checked_total(ResourceBound::PassMemory, current, additional)
            .map(|_| ())
    }

    /// A live check on this account only evaluates numeric limits.
    ///
    /// The check can refuse the amount. Success has no provider effects
    /// and never installs a cumulative registration.
    fn live_memory_admission_is_passive(&self) -> bool {
        false
    }

    /// Admits one independently owned managed source scratch grant.
    ///
    /// Each call receives a new private registration belonging to this grant.
    ///
    /// # Errors
    /// Original local or shared memory refusal.
    fn admit_source_scratch(
        &self,
        current: u64,
        additional: u64,
        registration: &mut Self::Registration,
    ) -> Result<(), Self::Error>;

    /// Allows synchronous source work to reuse an already-admitted live frame.
    ///
    /// Opt in only when source scratch uses the same numeric policy and custody
    /// as live memory. The caller still checks the original source execution.
    fn shares_live_and_source_admission(&self) -> bool {
        false
    }

    /// Checks original execution while a source reuses already-admitted local scratch.
    ///
    /// Providers returning `Some` support this check for the entire source operation.
    /// Providers returning `None` continue to admit individual scratch uses.
    fn local_source_checkpoint(&self) -> Option<Result<(), Self::Error>> {
        None
    }

    /// Whether every local source checkpoint succeeds without provider effects.
    ///
    /// This permits an exact byte proof to replace a redundant source replay.
    /// The caller still observes projection stops.
    fn local_source_checkpoint_is_inert(&self) -> bool {
        false
    }

    /// Authorizes the exact original workspace's diagnostic reservations before publication.
    ///
    /// Success invokes the continuation once with either live custody or the original
    /// authority to seal previously admitted reservations.
    ///
    /// # Errors
    /// The original provider refuses the diagnostic preparation.
    fn prepare_diagnostic_retention(
        &self,
        reservations: super::DiagnosticReservations<'_, '_>,
        resume: &mut super::DiagnosticContinuation<'_>,
    ) -> Result<(), Self::Error>;

    /// Adopts an owned live registration when this admission has cumulative accounting.
    ///
    /// # Errors
    /// Original account or memory admission refusal.
    fn adopt_live_memory(
        &self,
        _registration: &mut Option<LiveMemoryReservation>,
    ) -> Result<bool, Self::Error> {
        Ok(false)
    }
}

impl ResourceAdmission for ResourceBounds {
    type Error = ResourceBoundError;
    type Registration = ();

    fn resource_refusal(&self, cause: ResourceBoundError) -> Self::Error {
        cause
    }

    fn check(&self, bound: ResourceBound, attempted: u64) -> Result<(), Self::Error> {
        Self::check(self, bound, attempted)
    }

    fn check_pass_memory_extent(&self, extent: u64) -> Option<Result<(), Self::Error>> {
        Some(Self::check(self, ResourceBound::PassMemory, extent))
    }

    fn checked_total(
        &self,
        bound: ResourceBound,
        current: u64,
        additional: u64,
    ) -> Result<u64, Self::Error> {
        Self::checked_total(self, bound, current, additional)
    }

    fn live_memory_admission_is_passive(&self) -> bool {
        true
    }

    fn admit_source_scratch(
        &self,
        current: u64,
        additional: u64,
        registration: &mut (),
    ) -> Result<(), Self::Error> {
        self.admit_live_memory(current, additional, registration)
    }

    fn shares_live_and_source_admission(&self) -> bool {
        true
    }

    fn local_source_checkpoint(&self) -> Option<Result<(), Self::Error>> {
        Some(Ok(()))
    }

    fn local_source_checkpoint_is_inert(&self) -> bool {
        true
    }

    fn prepare_diagnostic_retention(
        &self,
        reservations: super::DiagnosticReservations<'_, '_>,
        resume: &mut super::DiagnosticContinuation<'_>,
    ) -> Result<(), Self::Error> {
        reservations.continue_live(resume);
        Ok(())
    }
}

impl ResourceAdmission for ResourceRun {
    type Error = ResourceRunError;
    type Registration = Option<LiveMemoryReservation>;

    fn resource_refusal(&self, cause: ResourceBoundError) -> Self::Error {
        Self::resource_refusal(self, cause)
    }

    fn check(&self, bound: ResourceBound, attempted: u64) -> Result<(), Self::Error> {
        if bound == ResourceBound::PassMemory
            && let Some(usage) = self.root_memory()?
        {
            return self.check_usage(bound, &usage, attempted);
        }
        if bound == ResourceBound::PassMemory
            && let Some(binding) = self.producer_memory()
        {
            let usage = crate::ResourceUsage::for_producer(&binding.parent, self.clone());
            return self.check_usage(bound, &usage, attempted);
        }
        Self::check(self, bound, attempted)
    }

    fn checked_total(
        &self,
        bound: ResourceBound,
        current: u64,
        additional: u64,
    ) -> Result<u64, Self::Error> {
        if bound == ResourceBound::PassMemory
            && let Some(usage) = self.root_memory()?
        {
            let total = current.checked_add(additional).ok_or_else(|| {
                self.resource_refusal(ResourceBoundError::AccountingOverflow {
                    bound,
                    current,
                    additional,
                })
            })?;
            self.check_usage(bound, &usage, total)?;
            return Ok(total);
        }
        if bound == ResourceBound::PassMemory
            && let Some(binding) = self.producer_memory()
        {
            let total = current.checked_add(additional).ok_or_else(|| {
                self.resource_refusal(ResourceBoundError::AccountingOverflow {
                    bound,
                    current,
                    additional,
                })
            })?;
            let usage = crate::ResourceUsage::for_producer(&binding.parent, self.clone());
            self.check_usage(bound, &usage, total)?;
            return Ok(total);
        }
        Self::checked_total(self, bound, current, additional)
    }

    fn admit_live_memory(
        &self,
        current: u64,
        additional: u64,
        registration: &mut Option<LiveMemoryReservation>,
    ) -> Result<(), Self::Error> {
        if let Some(usage) = self.root_memory()? {
            return self.admit_composite_live_memory(&usage, None, None, registration, additional);
        }
        let Some(binding) = self.producer_memory() else {
            return Self::checked_total(self, ResourceBound::PassMemory, current, additional)
                .map(|_| ());
        };
        let usage = crate::ResourceUsage::for_producer(&binding.parent, self.clone());
        self.admit_composite_live_memory(&usage, None, None, registration, additional)
    }

    fn admit_source_scratch(
        &self,
        current: u64,
        additional: u64,
        registration: &mut Option<LiveMemoryReservation>,
    ) -> Result<(), Self::Error> {
        self.admit_live_memory(current, additional, registration)
    }

    fn shares_live_and_source_admission(&self) -> bool {
        true
    }

    fn local_source_checkpoint(&self) -> Option<Result<(), Self::Error>> {
        Some((|| {
            if let Some(usage) = self.root_memory()? {
                return usage.validate_composite_execution(self, None, None);
            }
            if let Some(binding) = self.producer_memory() {
                let usage = crate::ResourceUsage::for_producer(&binding.parent, self.clone());
                return usage.validate_composite_execution(self, None, None);
            }
            self.validate_admission_execution()
        })())
    }

    fn prepare_diagnostic_retention(
        &self,
        reservations: super::DiagnosticReservations<'_, '_>,
        resume: &mut super::DiagnosticContinuation<'_>,
    ) -> Result<(), Self::Error> {
        self.validate_publication()?;
        if let Some(usage) = self.root_memory()? {
            return self.prepare_registered_diagnostic_retention(
                &usage,
                None,
                None,
                reservations,
                resume,
            );
        }
        if let Some(binding) = self.producer_memory() {
            let usage = crate::ResourceUsage::for_producer(&binding.parent, self.clone());
            return self.prepare_registered_diagnostic_retention(
                &usage,
                None,
                None,
                reservations,
                resume,
            );
        }
        reservations.continue_live(resume);
        Ok(())
    }

    fn adopt_live_memory(
        &self,
        registration: &mut Option<LiveMemoryReservation>,
    ) -> Result<bool, Self::Error> {
        let Some(registration) = registration else {
            return Ok(false);
        };
        if let Some(usage) = self.root_memory()? {
            self.adopt_composite_live_memory(&usage, None, None, registration)?;
            return Ok(true);
        }
        let Some(binding) = self.producer_memory() else {
            return Ok(false);
        };
        let usage = crate::ResourceUsage::for_producer(&binding.parent, self.clone());
        self.adopt_composite_live_memory(&usage, None, None, registration)?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::ResourceAdmission;
    use crate::{
        BoundDeclarations, BoundRole, ResourceBound, ResourceBoundError, ResourceBounds,
        ResourceRunError, ResourceRunOwner,
    };

    #[test]
    fn calculated_refusals_preserve_exact_operands_and_absorbing_run_state() {
        let bounds = ResourceBounds::default();
        let cause = ResourceBoundError::AccountingOverflow {
            bound: ResourceBound::PassMemory,
            current: u64::MAX,
            additional: 1,
        };
        assert_eq!(ResourceAdmission::resource_refusal(&bounds, cause), cause);
        let declarations: BoundDeclarations = [(ResourceBound::PassMemory, BoundRole::Attestation)]
            .into_iter()
            .collect();
        let owner = ResourceRunOwner::builder()
            .bounds(&bounds)
            .declarations(&declarations)
            .build();
        let resources = owner.resources();
        let failure = ResourceAdmission::resource_refusal(&resources, cause);
        assert_eq!(failure, ResourceRunError::Resource(cause));
        assert_eq!(owner.validate_publication(), Err(failure));
        let later = ResourceBoundError::RepresentationOverflow {
            bound: ResourceBound::PassMemory,
            value: u64::MAX,
            maximum: u64::from(u32::MAX),
        };
        assert_eq!(
            ResourceAdmission::resource_refusal(&resources, later),
            ResourceRunError::Resource(later)
        );
        assert_eq!(owner.validate_publication(), Err(failure));
    }

    #[test]
    fn calculated_refusals_cannot_bypass_resource_declarations() {
        let bounds = ResourceBounds::default();
        let declarations = BoundDeclarations::default();
        let owner = ResourceRunOwner::builder()
            .bounds(&bounds)
            .declarations(&declarations)
            .build();
        let cause = ResourceBoundError::AccountingOverflow {
            bound: ResourceBound::PassMemory,
            current: u64::MAX,
            additional: 1,
        };
        assert_eq!(
            ResourceAdmission::resource_refusal(&owner.resources(), cause),
            ResourceRunError::Undeclared {
                bound: ResourceBound::PassMemory
            }
        );
    }
}
