use precision_binary_model::InputIdentity;
use precision_claims::NamespaceId;
use precision_project_format::{EmissionMode, EmissionSink, HashSink};
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{ResourceAdmission, ResourceBound, ResourceBoundError};
use precision_store::{Store, StoreRead};
use std::ops::ControlFlow;

use super::journal::Journal;
use super::namespace_metadata_page::NamespaceMetadataPage;
use super::namespace_metadata_page_request::NamespaceMetadataPageRequest;
use super::namespace_metadata_position::NamespaceMetadataPosition;
use crate::derived::{CensusBudget, CensusCharges, catalog_projection, checked_emission_failure};
use crate::{DerivedError, JournalError, NamespaceMetadataSource, NamespaceSource};

/// Identity a metadata page is bound to: its revision, its role and the metadata of every namespace.
fn page_binding<A>(
    identity: &(crate::AnalysisRevision, (NamespaceSource, InputIdentity)),
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), InputIdentity>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let mut hash = HashSink::new();
    let emitted = precision_project_format::emit_scoped_checked(
        identity,
        EmissionMode::Identity,
        &mut hash,
        memory,
        &mut || checkpoint(),
    )
    .map_err(checked_emission_failure::<A>)?;
    Ok(emitted.map_continue(|()| hash.finish()))
}

/// Entry storage of a page of `limit` positions.
fn position_bytes(limit: usize) -> Result<u64, DerivedError> {
    let count = limit as u64;
    let element_bytes = size_of::<NamespaceMetadataPosition>() as u64;
    Ok(count
        .checked_mul(element_bytes)
        .ok_or(ResourceBoundError::MultiplicationOverflow {
            bound: ResourceBound::PassMemory,
            multiplicand: count,
            multiplier: element_bytes,
            maximum: u64::MAX,
        })?)
}

/// Admits the page's actual capacity and the consumer retained until delivery.
fn reserve_positions<'memory, 'resources, A>(
    memory: &'memory ScopedMemory<'resources, A>,
    capacity: usize,
    consumer_bytes: usize,
) -> Result<
    (
        Vec<NamespaceMetadataPosition>,
        precision_resource_bounds::MemoryReservation<'memory, 'resources, A>,
    ),
    JournalError,
>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let bytes = memory
        .checked_bytes(
            position_bytes(capacity)?,
            (size_of::<Vec<NamespaceMetadataPosition>>() + consumer_bytes) as u64,
        )
        .map_err(Into::<DerivedError>::into)?;
    let frame = memory.reserve(bytes).map_err(Into::<DerivedError>::into)?;
    let mut positions = Vec::new();
    positions.try_reserve_exact(capacity).map_err(|source| {
        DerivedError::MetadataPageAllocation {
            entries: capacity as u64,
            source,
        }
    })?;
    Ok((positions, frame))
}

/// Projects the binding of one admitted route, including routes outside the requested window.
fn metadata_identity<A>(
    reader: &dyn StoreRead,
    tables: &crate::derived::FamilyTables,
    namespace: &NamespaceId,
    source: NamespaceSource,
    bounds: &precision_resource_bounds::ResourceBounds,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), InputIdentity>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let result = crate::derived::with_metadata_source(
        reader,
        tables,
        namespace,
        source,
        memory,
        checkpoint,
        |source, checkpoint| source.binding(bounds, checkpoint),
    )?;
    Ok(match result {
        ControlFlow::Break(()) => ControlFlow::Break(()),
        ControlFlow::Continue(identity) => ControlFlow::Continue(identity?),
    })
}

impl<S: Store> Journal<S> {
    /// Binds complete source metadata before projecting a bounded window in the same committed reader.
    ///
    /// The caller retains the original account through source traversal, projection and response consumption.
    /// A nested source stop remains distinct from the consumer result.
    ///
    /// # Errors
    /// Original manifest, catalogue, role, continuation, allocation, admission or checkpoint refusal.
    /// Consumer failures remain separate and never produce a partial page.
    pub fn with_namespace_metadata_page<A, O, V>(
        &self,
        request: &NamespaceMetadataPageRequest,
        memory: &ScopedMemory<'_, A>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
        consume: impl FnOnce(&NamespaceMetadataPage<'_, '_, '_, A>) -> Result<ControlFlow<(), O>, V>,
    ) -> Result<ControlFlow<(), Result<O, V>>, JournalError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        if crate::derived::checked_checkpoint(&mut || checkpoint())?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if memory.admission().shares_live_and_source_admission() {
            self.metadata_page_with_budget(
                request,
                memory,
                checkpoint,
                consume,
                CensusBudget::new(&self.bounds, memory),
            )
        } else {
            self.metadata_page_with_budget(
                request,
                memory,
                checkpoint,
                consume,
                CensusBudget::independent(&self.bounds, memory),
            )
        }
    }

    fn metadata_page_with_budget<A, O, V>(
        &self,
        request: &NamespaceMetadataPageRequest,
        memory: &ScopedMemory<'_, A>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
        consume: impl FnOnce(&NamespaceMetadataPage<'_, '_, '_, A>) -> Result<ControlFlow<(), O>, V>,
        budget: CensusBudget<'_, '_, A, impl CensusCharges<A>>,
    ) -> Result<ControlFlow<(), Result<O, V>>, JournalError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        let reader = self.store.read()?;
        let manifest = crate::tables::read_manifest(&reader, &self.bounds, &self.format_version)?;
        let census = ScopedMemory::new(&budget);
        let ControlFlow::Continue(projection) = catalog_projection(
            &reader,
            manifest.selected_analysis_set(),
            &census,
            checkpoint,
            Some(&mut |_| checkpoint().map(ControlFlow::Continue)),
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let capacity = projection.page_capacity(request.limit);
        let (mut positions, _frame) = reserve_positions(memory, capacity, size_of_val(&consume))?;
        // The metadata hash is finished before the page hash starts. The consumer sees neither.
        let hash_frame = memory
            .reserve(size_of::<HashSink>() as u64)
            .map_err(Into::<DerivedError>::into)?;
        let mut metadata_hash = HashSink::new();
        let ControlFlow::Continue(()) = projection.visit(checkpoint, |namespace, tables| {
            let ControlFlow::Continue(identity) = metadata_identity(
                &reader,
                tables,
                &namespace,
                request.source,
                &self.bounds,
                memory,
                checkpoint,
            )?
            else {
                return Ok(ControlFlow::Break(()));
            };
            metadata_hash
                .accept(identity.digest())
                .map_err(JournalError::Emission)?;
            if positions.len() < capacity && request.after.is_none_or(|after| namespace > after) {
                positions.push(
                    NamespaceMetadataPosition::builder()
                        .namespace(namespace)
                        .generation(tables.generation())
                        .build(),
                );
            }
            Ok(ControlFlow::Continue(()))
        })?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let binding_frame = memory
            .reserve(
                size_of::<(crate::AnalysisRevision, (NamespaceSource, InputIdentity))>() as u64,
            )
            .map_err(Into::<DerivedError>::into)?;
        let revision = crate::AnalysisRevision::builder()
            .canonical(crate::tables::last_sequence(&reader, &self.bounds)?)
            .incarnation(projection.root.incarnation())
            .derived(projection.root.revision())
            .view(projection.view)
            .build();
        drop(projection);
        drop(budget);
        let page_identity = (revision, (request.source, metadata_hash.finish()));
        let ControlFlow::Continue(binding) = page_binding(&page_identity, memory, checkpoint)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if request.binding.is_some_and(|expected| expected != binding) {
            return Err(DerivedError::StaleCursor.into());
        }
        drop(hash_frame);
        drop(binding_frame);
        let _response = memory
            .reserve(
                (size_of::<NamespaceMetadataPage<'_, '_, '_, A>>()
                    + size_of::<Result<ControlFlow<(), O>, V>>()) as u64,
            )
            .map_err(Into::<DerivedError>::into)?;
        let page = NamespaceMetadataPage::builder()
            .reader(&reader)
            .memory(memory)
            .positions(&positions)
            .revision(revision)
            .binding(binding)
            .source(request.source)
            .build();
        checkpoint()?;
        let output = consume(&page);
        if matches!(output, Ok(ControlFlow::Continue(_))) {
            checkpoint()?;
        }
        Ok(match output {
            Ok(ControlFlow::Continue(value)) => ControlFlow::Continue(Ok(value)),
            Ok(ControlFlow::Break(())) => ControlFlow::Break(()),
            Err(cause) => ControlFlow::Continue(Err(cause)),
        })
    }

    /// Borrows one role's complete canonical metadata from one committed store snapshot.
    ///
    /// The caller owns the original memory account and checkpoint, and admits any retained projection.
    /// Unavailable confirmed baselines still expose logical control but have no producing record or attestation.
    /// A nested source stop remains distinct from the consumer result.
    ///
    /// # Errors
    /// Original store, route, source, admission or checkpoint refusal; consumer failures stay separate.
    pub fn with_namespace_metadata_from<A, O, V>(
        &self,
        namespace: NamespaceId,
        source: NamespaceSource,
        memory: &ScopedMemory<'_, A>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
        consume: impl FnOnce(
            &NamespaceMetadataSource<'_, '_, '_, A>,
            &dyn Fn() -> Result<(), JournalError>,
        ) -> Result<ControlFlow<(), O>, V>,
    ) -> Result<ControlFlow<(), Result<O, V>>, JournalError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        if precision_wire_model::projection_checkpoint()
            .map_err(DerivedError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        checkpoint()?;
        let reader = self.store.read()?;
        checkpoint()?;
        let tables = crate::derived::tables_of(&reader, namespace)?;
        crate::derived::with_metadata_source(
            &reader, &tables, &namespace, source, memory, checkpoint, consume,
        )
    }
}
