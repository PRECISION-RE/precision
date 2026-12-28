use precision_resource_bounds::{
    LiveMemoryReservation, ResourceAdmission, ResourceBound, ResourceBoundError, ResourceRun,
    ResourceRunError, ResourceRunOwner, ResourceUsage, RunAttestation,
};

use super::{DerivedAttestationError, DerivedError, DerivedRecipe};

/// Actual quiescent producer and enclosing operation capabilities for a writer.
///
/// The caller completes and joins producer work before entering publication.
#[derive(Debug, bon::Builder)]
pub struct PublicationResources<'a> {
    producer: &'a ResourceRunOwner,
    enclosing: Option<&'a ResourceRun>,
    enclosing_context: Option<&'a precision_pass_host::PassContext>,
}

impl ResourceAdmission for PublicationResources<'_> {
    type Error = ResourceRunError;

    type Registration = Option<precision_resource_bounds::LiveMemoryReservation>;
    fn resource_refusal(&self, cause: ResourceBoundError) -> Self::Error {
        self.producer.resources().resource_refusal(cause)
    }

    fn check(&self, bound: ResourceBound, attempted: u64) -> Result<(), Self::Error> {
        if bound == ResourceBound::PassMemory {
            let usage = self.producer_memory()?;
            return self.producer.resources().check_composite_live_memory(
                &usage,
                self.enclosing,
                attempted,
            );
        }
        self.producer.resources().check(bound, attempted)?;
        if let Some(enclosing) = self.enclosing {
            enclosing.check(bound, attempted)?;
        }
        if let Some(context) = self.enclosing_context {
            context.resources().check(bound, attempted)?;
        }
        Ok(())
    }

    fn checked_total(
        &self,
        bound: ResourceBound,
        current: u64,
        additional: u64,
    ) -> Result<u64, Self::Error> {
        if bound == ResourceBound::PassMemory {
            let total = self
                .producer
                .resources()
                .checked_total(bound, current, additional)?;
            let usage = self.producer_memory()?;
            self.producer
                .resources()
                .check_composite_live_memory(&usage, self.enclosing, total)?;
            return Ok(total);
        }
        let total = self
            .producer
            .resources()
            .checked_total(bound, current, additional)?;
        if let Some(enclosing) = self.enclosing {
            enclosing.checked_total(bound, current, additional)?;
        }
        if let Some(context) = self.enclosing_context {
            context.resources().check(bound, total)?;
        }
        Ok(total)
    }

    fn admit_live_memory(
        &self,
        current: u64,
        additional: u64,
        registration: &mut Option<LiveMemoryReservation>,
    ) -> Result<(), Self::Error> {
        let _ = current;
        let producer = self.producer.resources();
        let usage = self.producer_memory()?;
        producer.admit_composite_live_memory(
            &usage,
            self.enclosing,
            None,
            registration,
            additional,
        )?;
        Ok(())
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
            let usage = self.producer_memory()?;
            usage.validate_composite_execution(&self.producer.resources(), self.enclosing, None)?;
            Ok(())
        })())
    }

    fn prepare_diagnostic_retention(
        &self,
        reservations: precision_resource_bounds::DiagnosticReservations<'_, '_>,
        resume: &mut precision_resource_bounds::DiagnosticContinuation<'_>,
    ) -> Result<(), Self::Error> {
        let usage = self.producer_memory()?;
        self.producer
            .resources()
            .prepare_registered_diagnostic_retention(
                &usage,
                self.enclosing,
                None,
                reservations,
                resume,
            )
    }

    fn adopt_live_memory(
        &self,
        registration: &mut Option<LiveMemoryReservation>,
    ) -> Result<bool, Self::Error> {
        let Some(registration) = registration else {
            return Ok(false);
        };
        let producer = self.producer.resources();
        let usage = self.producer_memory()?;
        producer.adopt_composite_live_memory(&usage, self.enclosing, None, registration)?;
        Ok(true)
    }
}

impl PublicationResources<'_> {
    pub(crate) fn validate_certificate_context(
        &self,
        context: &precision_pass_host::PassContext,
    ) -> Result<(), DerivedError> {
        context.validate_producer_memory_of(self.producer)?;
        context.checkpoint().inspect_err(|error| {
            tracing::info!(?error, "certificate context checkpoint refused");
        })?;
        Ok(())
    }

    fn producer_memory(&self) -> Result<ResourceUsage, ResourceRunError> {
        if let Some(context) = self.enclosing_context {
            context.validate_original_parent_of(self.producer)?;
        }
        self.producer.producer_memory()
    }

    /// Checks the original live deadlines and absorbing execution refusals.
    ///
    /// # Errors
    /// The original producer or enclosing run refusal.
    pub fn validate_execution(&self) -> Result<(), DerivedError> {
        self.producer
            .resources()
            .validate_publication()
            .inspect_err(|error| {
                tracing::info!(?error, "producer resource validation refused");
            })?;
        if let Some(enclosing) = self.enclosing {
            enclosing.validate_publication().inspect_err(|error| {
                tracing::info!(?error, "supplemental resource validation refused");
            })?;
        }
        self.producer_memory()?;
        self.producer.validate_publication().inspect_err(|error| {
            tracing::info!(?error, "producer authority validation refused");
        })?;
        if let Some(context) = self.enclosing_context {
            context
                .resources()
                .validate_publication()
                .inspect_err(|error| {
                    tracing::info!(?error, "enclosing resource validation refused");
                })?;
            context.checkpoint().inspect_err(|error| {
                tracing::info!(?error, "enclosing context checkpoint refused");
            })?;
        }
        Ok(())
    }

    pub(crate) fn validate(&self, recipe: &DerivedRecipe) -> Result<(), DerivedError> {
        self.validate_execution()?;
        let actual = self.producer.resources().identity_bounds();
        if actual != recipe.bounds {
            return Err(DerivedAttestationError::IdentityMismatch {
                namespace: recipe.namespace()?,
                expected: recipe.bounds.clone(),
                actual,
            }
            .into());
        }
        Ok(())
    }

    pub(crate) fn attestation(
        &self,
        recipe: &DerivedRecipe,
    ) -> Result<RunAttestation, DerivedError> {
        self.validate(recipe)?;
        Ok(self.producer.attestation()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_pass_host::{PassBudget, PassContext};
    use precision_resource_bounds::ScopedMemory;
    use precision_resource_bounds::{BoundDeclarations, BoundRole, ResourceBounds};

    fn producer_metadata(bounds: &ResourceBounds, declarations: &BoundDeclarations) -> u64 {
        let parent = ResourceRunOwner::builder()
            .bounds(bounds)
            .declarations(declarations)
            .build();
        let context = PassContext::builder()
            .resources(parent.resources())
            .deadline(precision_pass_host::Deadline::starting_now(
                bounds.pass_time_budget(),
            ))
            .build();
        let (producer, _) = context.producer_scope(bounds, declarations).unwrap();
        let resources = PublicationResources::builder()
            .producer(&producer)
            .enclosing_context(&context)
            .build();
        let memory = ScopedMemory::new(&resources);
        let Err(ResourceRunError::Resource(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            limit: 65_536,
            attempted,
        })) = memory.reserve(65_536)
        else {
            panic!("producer metadata must overlap the full memory limit");
        };
        let metadata = attempted - 65_536;
        assert!(metadata < 2_768);
        metadata
    }

    #[test]
    fn publication_scratch_overlaps_the_enclosing_retained_payload() {
        let bounds = ResourceBounds::builder().pass_memory_bytes(65_536).build();
        let declarations: BoundDeclarations = [
            (ResourceBound::PassMemory, BoundRole::Attestation),
            (ResourceBound::PassTimeBudget, BoundRole::Attestation),
        ]
        .into_iter()
        .collect();
        let metadata = producer_metadata(&bounds, &declarations);
        let enclosing = ResourceRunOwner::builder()
            .bounds(&bounds)
            .declarations(&declarations)
            .build();
        let context = PassContext::builder()
            .resources(enclosing.resources())
            .deadline(precision_pass_host::Deadline::starting_now(
                bounds.pass_time_budget(),
            ))
            .build();
        let (producer, _) = context.producer_scope(&bounds, &declarations).unwrap();
        let mut budget = PassBudget::new(&context);
        budget.charge_payload(32_768).unwrap();
        let resources = PublicationResources::builder()
            .producer(&producer)
            .enclosing_context(&context)
            .build();
        let memory = ScopedMemory::new(&resources);
        let sibling = memory.reserve(30_000).unwrap();
        assert!(
            matches!(memory.reserve(5_000), Err(ResourceRunError::Resource(
            ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: 65_536, attempted }
        )) if attempted == metadata + 32_768 + 30_000 + 5_000)
        );
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn nested_workspaces_share_the_producer_limit_under_the_same_context() {
        let producer_bounds = ResourceBounds::builder().pass_memory_bytes(65_536).build();
        let enclosing_bounds = ResourceBounds::builder()
            .pass_memory_bytes(u64::MAX)
            .build();
        let declarations: BoundDeclarations = [
            (ResourceBound::PassMemory, BoundRole::Attestation),
            (ResourceBound::PassTimeBudget, BoundRole::Attestation),
        ]
        .into_iter()
        .collect();
        let metadata = producer_metadata(&producer_bounds, &declarations);
        let enclosing = ResourceRunOwner::builder()
            .bounds(&enclosing_bounds)
            .declarations(&declarations)
            .build();
        let context = PassContext::builder()
            .resources(enclosing.resources())
            .deadline(precision_pass_host::Deadline::starting_now(
                enclosing_bounds.pass_time_budget(),
            ))
            .build();
        let (producer, _) = context
            .producer_scope(&producer_bounds, &declarations)
            .unwrap();
        let resources = PublicationResources::builder()
            .producer(&producer)
            .enclosing_context(&context)
            .build();
        let first = ScopedMemory::new(&resources);
        let second = ScopedMemory::new(&resources);
        let held = first.reserve(40_000).unwrap();
        assert!(
            matches!(second.reserve(30_000), Err(ResourceRunError::Resource(
            ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: 65_536, attempted }
        )) if attempted == metadata + 40_000 + 30_000)
        );
        drop(held);
        let held = second.reserve(30_000).unwrap();
        drop(held);
    }

    #[test]
    fn publication_rejects_a_fresh_context_over_the_original_parent_run() {
        let bounds = ResourceBounds::default();
        let declarations: BoundDeclarations = [
            (ResourceBound::PassMemory, BoundRole::Attestation),
            (ResourceBound::PassTimeBudget, BoundRole::Attestation),
        ]
        .into_iter()
        .collect();
        let parent = ResourceRunOwner::builder()
            .bounds(&bounds)
            .declarations(&declarations)
            .build();
        let context = PassContext::builder()
            .resources(parent.resources())
            .deadline(precision_pass_host::Deadline::starting_now(
                bounds.pass_time_budget(),
            ))
            .build();
        let (producer, _) = context.producer_scope(&bounds, &declarations).unwrap();
        let replacement = PassContext::builder()
            .resources(parent.resources())
            .deadline(precision_pass_host::Deadline::starting_now(
                bounds.pass_time_budget(),
            ))
            .build();
        let resources = PublicationResources::builder()
            .producer(&producer)
            .enclosing_context(&replacement)
            .build();
        let memory = ScopedMemory::new(&resources);
        assert!(matches!(
            memory.reserve(1),
            Err(ResourceRunError::MemoryAccountMismatch)
        ));
        assert_eq!(memory.retained_bytes(), 0);
        assert_eq!(
            producer.validate_publication(),
            Err(ResourceRunError::MemoryAccountMismatch)
        );
        let correct = PublicationResources::builder()
            .producer(&producer)
            .enclosing_context(&context)
            .build();
        let without_parent = PublicationResources::builder().producer(&producer).build();
        for retry in [correct, without_parent] {
            assert!(matches!(
                retry.validate_execution(),
                Err(DerivedError::Graph(
                    precision_pass_host::PassStop::ResourceAdmission(
                        ResourceRunError::MemoryAccountMismatch
                    )
                ))
            ));
        }
    }

    #[test]
    fn raw_enclosing_refusal_precedes_inherited_parent_refusal() {
        let bounds = ResourceBounds::default();
        let declarations: BoundDeclarations = [
            (ResourceBound::PassMemory, BoundRole::Attestation),
            (ResourceBound::PassTimeBudget, BoundRole::Attestation),
        ]
        .into_iter()
        .collect();
        let parent = ResourceRunOwner::builder()
            .bounds(&bounds)
            .declarations(&declarations)
            .build();
        let context = PassContext::builder()
            .resources(parent.resources())
            .deadline(precision_pass_host::Deadline::starting_now(
                bounds.pass_time_budget(),
            ))
            .build();
        let (producer, _) = context.producer_scope(&bounds, &declarations).unwrap();
        let raw_bounds = ResourceBounds::builder().pass_memory_bytes(0).build();
        let raw_owner = ResourceRunOwner::builder()
            .bounds(&raw_bounds)
            .declarations(&declarations)
            .build();
        let raw = raw_owner.resources();
        let expected = raw.check(ResourceBound::PassMemory, 1).unwrap_err();
        parent
            .resources()
            .check(ResourceBound::PassMemory, u64::MAX)
            .unwrap_err();
        let resources = PublicationResources::builder()
            .producer(&producer)
            .enclosing(&raw)
            .enclosing_context(&context)
            .build();
        assert!(
            matches!(resources.validate_execution(), Err(DerivedError::Bound(actual))
            if matches!(expected, ResourceRunError::Resource(expected) if actual == expected))
        );
    }

    #[test]
    fn raw_enclosing_refusal_precedes_a_nested_aliased_parent() {
        let bounds = ResourceBounds::default();
        let declarations: BoundDeclarations = [
            (ResourceBound::PassMemory, BoundRole::Attestation),
            (ResourceBound::PassTimeBudget, BoundRole::Attestation),
        ]
        .into_iter()
        .collect();
        let root = ResourceRunOwner::builder()
            .bounds(&bounds)
            .declarations(&declarations)
            .build();
        let context = PassContext::builder()
            .resources(root.resources())
            .deadline(precision_pass_host::Deadline::starting_now(
                bounds.pass_time_budget(),
            ))
            .build();
        let (_first, first_context) = context.producer_scope(&bounds, &declarations).unwrap();
        let alias = first_context.with_resources(root.resources());
        let (producer, _) = alias.producer_scope(&bounds, &declarations).unwrap();
        let raw_bounds = ResourceBounds::builder().pass_memory_bytes(0).build();
        let raw_owner = ResourceRunOwner::builder()
            .bounds(&raw_bounds)
            .declarations(&declarations)
            .build();
        let raw = raw_owner.resources();
        let expected = raw.check(ResourceBound::PassMemory, 1).unwrap_err();
        root.resources()
            .check(ResourceBound::PassMemory, u64::MAX)
            .unwrap_err();
        let resources = PublicationResources::builder()
            .producer(&producer)
            .enclosing(&raw)
            .enclosing_context(&alias)
            .build();
        assert!(
            matches!(resources.validate_execution(), Err(DerivedError::Bound(actual))
            if matches!(expected, ResourceRunError::Resource(expected) if actual == expected))
        );
    }
}
