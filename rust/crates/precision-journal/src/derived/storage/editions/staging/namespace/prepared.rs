use precision_claims::NamespaceId;
use precision_resource_bounds::{MemoryReservation, ScopedMemory};
use precision_resource_bounds::{ResourceAdmission, RunAttestation};
use std::ops::ControlFlow;

use super::NamespacePreparationError;
use crate::derived::DerivedAttestationError;
use crate::derived::storage::editions::candidate_items::measure_candidate;
use crate::derived::storage::editions::location::EditionLocation;
use crate::derived::storage::editions::namespace_candidate::NamespaceCandidate;
use crate::derived::storage::editions::prepared_production::PreparedProduction;
use crate::derived::storage::emission::hash_value_checked;
use crate::derived::storage::namespace_measures::{NamespaceMeasures, ReservedNamespaceMeasures};
use crate::{DerivedError, JournalError};

/// Actual candidate and complete source facts retaining their original result admissions.
#[derive(Debug)]
pub(in crate::derived::storage::editions) struct PreparedNamespace<
    'candidate,
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
> {
    pub(super) candidate: NamespaceCandidate<'candidate>,
    pub(super) attestation: Option<&'candidate RunAttestation>,
    pub(super) production: PreparedProduction<'candidate, 'memory, 'resources, A>,
    pub(super) measured: ReservedNamespaceMeasures<'memory, 'resources, A>,
    pub(super) memory: &'memory ScopedMemory<'resources, A>,
    _reservation: MemoryReservation<'memory, 'resources, A>,
}

impl<'candidate, 'memory, 'resources, A> PreparedNamespace<'candidate, 'memory, 'resources, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    /// Binds one actual immutable candidate and attestation without an owned historical header.
    ///
    /// # Errors
    /// Original admission/checkpoint, candidate order, namespace or producing-attestation binding refusal.
    pub(in crate::derived::storage::editions) fn prepare(
        namespace: NamespaceId,
        candidate: impl Into<NamespaceCandidate<'candidate>>,
        attestation: Option<&'candidate RunAttestation>,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), Self>, NamespacePreparationError> {
        if precision_wire_model::projection_checkpoint()
            .map_err(DerivedError::from)
            .map_err(JournalError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let checked = checkpoint();
        if precision_wire_model::projection_checkpoint()
            .map_err(DerivedError::from)
            .map_err(JournalError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        checked?;
        let candidate = candidate.into();
        let own_bytes = size_of::<Self>()
            - size_of::<PreparedProduction<'_, '_, '_, A>>()
            - size_of::<ReservedNamespaceMeasures<'_, '_, A>>();
        let reservation = memory
            .reserve(own_bytes as u64)
            .map_err(Into::<DerivedError>::into)
            .map_err(JournalError::from)?;
        let _namespace = memory
            .reserve(size_of::<NamespaceId>() as u64)
            .map_err(Into::<DerivedError>::into)
            .map_err(JournalError::from)?;
        let ControlFlow::Continue(measured) =
            measure_candidate(namespace, candidate, memory, checkpoint)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let attestation_frame =
            memory.reserve(size_of::<Option<precision_binary_model::InputIdentity>>() as u64);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _attestation = attestation_frame
            .map_err(Into::<DerivedError>::into)
            .map_err(JournalError::from)?;
        let attestation_identity = if let Some(value) = attestation {
            let ControlFlow::Continue(identity) = hash_value_checked(value, memory, checkpoint)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            Some(identity)
        } else {
            None
        };
        let ControlFlow::Continue(production) = PreparedProduction::from_candidate(
            candidate,
            measured.measures(),
            attestation_identity,
            memory,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let expected = production.location().namespace;
        if namespace != expected {
            return Err(NamespacePreparationError::Namespace {
                expected,
                actual: namespace,
            });
        }
        if let Some(attestation) = attestation {
            if crate::derived::checked_checkpoint(checkpoint)?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            if let Some(bound) = crate::derived::attestations::attestation_identity_overlap(
                candidate.recipe,
                attestation,
            ) {
                return Err(JournalError::Derived(DerivedError::from(
                    DerivedAttestationError::IdentityOverlap { namespace, bound },
                ))
                .into());
            }
        }
        if crate::derived::checked_checkpoint(checkpoint)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(Self {
            candidate,
            attestation,
            production,
            measured,
            memory,
            _reservation: reservation,
        }))
    }
}

impl<A: ResourceAdmission + ?Sized> PreparedNamespace<'_, '_, '_, A> {
    /// Complete source identity borrowed under the live preparation grant.
    pub(in crate::derived::storage::editions) fn location(&self) -> &EditionLocation {
        self.production.location()
    }

    /// Actual candidate item facts borrowed under their retained result grant.
    pub(in crate::derived::storage::editions) fn measures(&self) -> &NamespaceMeasures {
        self.measured.measures()
    }
}
