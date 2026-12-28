use std::ops::ControlFlow;

use precision_binary_model::InputIdentity;
use precision_resource_bounds::ResourceAdmission;
use precision_resource_bounds::{MemoryReservation, ScopedMemory};
use precision_wire_model::{Projection, ProjectionError, project};

pub(super) use self::error::PreparedProductionError;
use self::metadata::ProductionMetadata;
use super::location::EditionLocation;
use super::namespace_candidate::NamespaceCandidate;
use super::production::NamespaceProduction;
#[cfg(test)]
use crate::derived::NamespaceHeader;
use crate::derived::storage::namespace_measures::NamespaceMeasures;
use crate::derived::{DerivedError, DerivedRecipe};

mod error;
mod metadata;

/// Borrowed candidate producing fields with their retained workspace admission.
#[derive(Debug)]
pub(super) struct PreparedProduction<'recipe, 'memory, 'resources, A: ResourceAdmission + ?Sized> {
    location: EditionLocation,
    value: NamespaceProduction<&'recipe DerivedRecipe>,
    memory: &'memory ScopedMemory<'resources, A>,
    _reservation: MemoryReservation<'memory, 'resources, A>,
}

impl<'recipe, A: ResourceAdmission + ?Sized> PreparedProduction<'recipe, '_, '_, A> {
    /// Producing key identity borrowed under the preparation's live reservation.
    pub(super) const fn location(&self) -> &EditionLocation {
        &self.location
    }

    /// Complete producing envelope borrowed under its live result reservation.
    pub(super) const fn value(&self) -> &NamespaceProduction<&'recipe DerivedRecipe> {
        &self.value
    }
}

impl<'recipe, 'memory, 'resources, A> PreparedProduction<'recipe, 'memory, 'resources, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    /// Combines borrowed recipe metadata with independently measured physical item facts.
    ///
    /// # Errors
    /// Original resource, producing evidence, namespace projection or identity emission refusal.
    #[cfg(test)]
    pub(super) fn from_header(
        header: &'recipe NamespaceHeader,
        items: &NamespaceMeasures,
        producing_attestation: Option<InputIdentity>,
        memory: &'memory ScopedMemory<'resources, A>,
    ) -> Result<ControlFlow<(), Self>, PreparedProductionError> {
        Self::prepare(
            &ProductionMetadata::from(header),
            items,
            producing_attestation,
            memory,
        )
    }

    /// Borrows actual publication metadata without constructing a historical header.
    ///
    /// # Errors
    /// Original resource, producing evidence, namespace projection or identity emission refusal.
    pub(super) fn from_candidate(
        candidate: impl Into<NamespaceCandidate<'recipe>>,
        items: &NamespaceMeasures,
        producing_attestation: Option<InputIdentity>,
        memory: &'memory ScopedMemory<'resources, A>,
    ) -> Result<ControlFlow<(), Self>, PreparedProductionError> {
        Self::prepare(
            &ProductionMetadata::from(candidate.into()),
            items,
            producing_attestation,
            memory,
        )
    }

    fn prepare(
        metadata: &ProductionMetadata<'recipe>,
        items: &NamespaceMeasures,
        producing_attestation: Option<InputIdentity>,
        memory: &'memory ScopedMemory<'resources, A>,
    ) -> Result<ControlFlow<(), Self>, PreparedProductionError> {
        if precision_wire_model::projection_checkpoint()
            .map_err(DerivedError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let reservation = memory.reserve(size_of::<Self>() as u64);
        if precision_wire_model::projection_checkpoint()
            .map_err(DerivedError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let reservation = reservation.map_err(Into::<DerivedError>::into)?;
        let value = {
            let frame_bytes = (size_of::<
                Option<Result<ControlFlow<(), precision_claims::NamespaceId>, DerivedError>>,
            >() + size_of::<ProductionMetadata<'recipe>>()
                + size_of::<Result<Projection, ProjectionError>>())
                as u64;
            let transient = memory.reserve(frame_bytes);
            if precision_wire_model::projection_checkpoint()
                .map_err(DerivedError::from)?
                .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            let _transient = transient.map_err(Into::<DerivedError>::into)?;
            let mut namespace = None;
            let projected = project(metadata.recipe, &mut |node| {
                namespace = Some(crate::derived::recipe::namespace_of_source(node, memory));
                ControlFlow::Continue(())
            })
            .map_err(DerivedError::from)?;
            if projected != Projection::Completed {
                if precision_wire_model::projection_checkpoint()
                    .map_err(DerivedError::from)?
                    .is_break()
                {
                    return Ok(ControlFlow::Break(()));
                }
                return Err(DerivedError::from(ProjectionError::ProducerStopped).into());
            }
            let ControlFlow::Continue(namespace) =
                namespace.ok_or_else(|| DerivedError::from(ProjectionError::ZeroRoot))??
            else {
                return Ok(ControlFlow::Break(()));
            };
            NamespaceProduction::require_execution_binding(
                || namespace,
                metadata.read_revision.is_some(),
                producing_attestation,
            )?;
            NamespaceProduction {
                namespace,
                recipe: metadata.recipe,
                read_revision: metadata.read_revision,
                mapping: metadata.mapping,
                evidence: metadata.evidence,
                bytes: items.bytes,
                memory: items.memory,
                counts: items.counts,
                content_digest: items.content_digest,
                producing_attestation,
            }
        };
        if precision_wire_model::projection_checkpoint()
            .map_err(DerivedError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let location = EditionLocation {
            namespace: value.namespace,
            edition: value.identity_in(memory)?,
        };
        Ok(ControlFlow::Continue(Self {
            location,
            value,
            memory,
            _reservation: reservation,
        }))
    }

    /// Stages this exact immutable envelope under the original workspace and caller checkpoint.
    ///
    /// # Errors
    /// Original admission, checkpoint, backend or immutable-key conflict.
    pub(super) fn stage(
        &self,
        writer: &mut impl precision_store::StoreWriter,
        tables: &crate::derived::FamilyTables,
        checkpoint: &mut impl FnMut() -> Result<(), crate::JournalError>,
    ) -> Result<
        std::ops::ControlFlow<(), super::staging::ReservedEditionWrite<'memory, 'resources, A>>,
        super::staging::ImmutableStageError,
    > {
        super::staging::stage_production(
            writer,
            tables,
            self.location,
            self.value(),
            self.memory,
            checkpoint,
        )
    }
}

#[cfg(test)]
mod tests;
