use std::{cell::RefCell, ops::ControlFlow};

use precision_claims::NamespaceId;
use precision_project_format::EmissionMode;
use precision_resource_bounds::{
    MemoryReservation, ResourceAdmission, ResourceBounds, RunAttestation, ScopedMemory,
};
use precision_store::StoreWriter;

use super::CatalogWrite;
use super::error::CatalogWriteError;
use super::operation::CatalogOperation;
use crate::derived::accounting::{RowDiff, add};
use crate::derived::storage::editions::{
    NamespaceCandidate, NamespaceChange, PhysicalChanges, PreparedNamespaceChange,
    PreparedNamespaceRemoval,
};
use crate::derived::storage::emission::length;
use crate::derived::storage::stored_row::row_failure;
use crate::derived::storage::{
    CatalogRoot, ReservedCatalogRoot, ScopedFamilyDirectory, WriteIntent, WriteKind, usage,
};
use crate::derived::{
    CatalogNamespace, DERIVED_CATALOG_KEY, DerivedCatalog, FamilyTables, ScopedFamilyTables,
};
use crate::{DerivedError, JournalError, NamespaceState, PendingCause};

/// Admits the complete proposed catalogue before effects and retains preparations through completion.
///
/// The completion owns and commits the writer; every error abandons it with all prepared changes.
pub(crate) fn with_catalog_changes<W, A, T>(
    writer: W,
    request: CatalogWrite<'_, '_, A>,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    complete: impl FnOnce(W) -> Result<T, JournalError>,
) -> Result<ControlFlow<(), T>, JournalError>
where
    W: StoreWriter,
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let memory = ScopedMemory::new(request.admission);
    with_catalog_changes_in(writer, request, &memory, checkpoint, complete)
}

/// Retains the caller's live admission account through catalogue completion.
#[tracing::instrument(level = "info", skip_all, err)]
pub(crate) fn with_catalog_changes_in<W, A, T>(
    mut writer: W,
    request: CatalogWrite<'_, '_, A>,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    complete: impl FnOnce(W) -> Result<T, JournalError>,
) -> Result<ControlFlow<(), T>, JournalError>
where
    W: StoreWriter,
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let CatalogWrite {
        before,
        after,
        bounds,
        admission,
        intent,
        publication,
        recovered,
    } = request;
    let checked = checkpoint();
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    checked?;
    let sides = CatalogSides { before, after };
    let forced = publication.map(|(namespace, _)| namespace);
    let ControlFlow::Continue(count) = count_targets(sides, forced, checkpoint)? else {
        return Ok(ControlFlow::Break(()));
    };
    let _target_frame = memory
        .reserve(size_of::<Vec<NamespaceId>>() as u64)
        .map_err(Into::<DerivedError>::into)?;
    let _target_items = memory
        .reserve(allocation_bytes(
            count,
            size_of::<NamespaceId>(),
            admission,
        )?)
        .map_err(Into::<DerivedError>::into)?;
    let ControlFlow::Continue(targets) = collect_targets(sides, forced, count, checkpoint)? else {
        return Ok(ControlFlow::Break(()));
    };
    let mut tables = Vec::new();
    let _tables = reserve_family_tables(&mut tables, targets.len(), admission, memory)?;
    if prepare_tables(
        &writer,
        sides,
        bounds,
        &targets,
        &mut tables,
        memory,
        checkpoint,
    )?
    .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let inline = moves_one_state(&writer, sides, publication.is_some(), &targets);
    let plan_bytes = PreparedOperations::<A>::plan_bytes(inline, targets.len(), admission)?;
    let _plan_storage = memory
        .reserve(plan_bytes)
        .map_err(Into::<DerivedError>::into)?;
    let mut operations = PreparedOperations::for_targets(inline, targets.len())?;
    let ControlFlow::Continue((changes, routes)) = prepare_target_operations(
        &writer,
        sides,
        (&targets, &tables),
        publication,
        memory,
        checkpoint,
        &mut operations,
    )?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let proposal = Proposal {
        sides,
        bounds,
        intent,
        recovered,
        targets: &targets,
        changes,
        routes,
    };
    let ControlFlow::Continue(proposed) = proposal.admit(&writer, memory, checkpoint)? else {
        return Ok(ControlFlow::Break(()));
    };
    if crate::derived::checked_checkpoint(&mut *checkpoint)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    if proposal
        .stage(&mut writer, &proposed, &mut operations, memory, checkpoint)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    if crate::derived::checked_checkpoint(&mut *checkpoint)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let completed = complete(writer);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    completed.map(ControlFlow::Continue)
}

fn prepare_target_operations<'catalog, 'memory, 'resources, A>(
    writer: &impl StoreWriter,
    sides: CatalogSides<'catalog>,
    (targets, tables): (
        &[NamespaceId],
        &'memory [ScopedFamilyTables<'_, 'resources, A>],
    ),
    publication: Option<(NamespaceId, &'catalog RunAttestation)>,
    memory: &'memory ScopedMemory<'resources, A>,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    operations: &mut PreparedOperations<'catalog, 'memory, 'resources, A>,
) -> Result<ControlFlow<(), (PhysicalChanges, RowDiff)>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let mut changes = PhysicalChanges::default();
    let mut routes = RowDiff::default();
    tracing::debug!(
        phase = "namespace change preparation",
        "catalogue write phase entered"
    );
    for (namespace, tables) in targets.iter().zip(tables) {
        if crate::derived::checked_checkpoint(&mut *checkpoint)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let ControlFlow::Continue(operation) = prepare_operation(
            writer,
            sides,
            (*namespace, tables.tables()),
            publication,
            memory,
            checkpoint,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        changes = changes.combined(operation.physical_changes())?;
        routes = routes.combined(sides.route_change(namespace))?;
        operations.push(operation);
    }
    tracing::debug!(
        phase = "namespace change preparation",
        count = targets.len(),
        "catalogue write phase completed"
    );
    Ok(ControlFlow::Continue((changes, routes)))
}

fn reserve_family_tables<'memory, 'resources, A>(
    tables: &mut Vec<ScopedFamilyTables<'memory, 'resources, A>>,
    count: usize,
    admission: &A,
    memory: &'memory ScopedMemory<'resources, A>,
) -> Result<MemoryReservation<'memory, 'resources, A>, DerivedError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    // TODO: Admit owned family-name capacities and full enclosing caller/backend residency.
    let storage = memory
        .reserve(allocation_bytes(
            count,
            size_of::<ScopedFamilyTables<'_, '_, A>>(),
            admission,
        )?)
        .map_err(Into::<DerivedError>::into)?;
    tables.try_reserve_exact(count).map_err(row_failure)?;
    Ok(storage)
}

/// Whether the write only moves the state of one namespace whose productions stay as they are.
fn moves_one_state(
    writer: &impl StoreWriter,
    sides: CatalogSides<'_>,
    publishes: bool,
    targets: &[NamespaceId],
) -> bool {
    let [namespace] = targets else {
        return false;
    };
    writer.has_stable_read_view()
        && !publishes
        && sides
            .before
            .namespaces
            .get(namespace)
            .zip(sides.after.namespaces.get(namespace))
            .is_some_and(|(previous, next)| same_production(previous, next))
}

/// Operations of the targets in their order, stored where the plan admitted them.
#[expect(
    clippy::large_enum_variant,
    reason = "the inline slot is admitted at the size of its operation"
)]
enum PreparedOperations<'catalog, 'memory, 'resources, A: ResourceAdmission + ?Sized> {
    /// The only operation of a plan without allocation.
    Inline(Option<CatalogOperation<'catalog, 'memory, 'resources, A>>),
    /// One operation per target, in admitted storage.
    Many(Vec<CatalogOperation<'catalog, 'memory, 'resources, A>>),
}

impl<'catalog, 'memory, 'resources, A: ResourceAdmission + ?Sized>
    PreparedOperations<'catalog, 'memory, 'resources, A>
{
    /// Bytes the plan retains besides the preparations its operations account for themselves.
    fn plan_bytes(inline: bool, count: usize, admission: &A) -> Result<u64, JournalError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>>,
    {
        if !inline {
            return Ok(allocation_bytes(
                count,
                size_of::<CatalogOperation<'_, '_, '_, A>>(),
                admission,
            )?);
        }
        // The prepared change already owns its live control and release fields.
        // The inline slot adds only the outer storage state.
        Ok((size_of::<Option<CatalogOperation<'_, '_, '_, A>>>()
            - size_of::<PreparedNamespaceChange<'_, '_, '_, A>>()
            + size_of::<bool>()) as u64)
    }

    /// Storage for the operations of `count` targets.
    fn for_targets(inline: bool, count: usize) -> Result<Self, JournalError> {
        if inline {
            return Ok(Self::Inline(None));
        }
        let mut operations = Vec::new();
        operations.try_reserve_exact(count).map_err(row_failure)?;
        Ok(Self::Many(operations))
    }

    fn push(&mut self, operation: CatalogOperation<'catalog, 'memory, 'resources, A>) {
        match self {
            Self::Inline(slot) => *slot = Some(operation),
            Self::Many(operations) => operations.push(operation),
        }
    }

    fn as_mut_slice(&mut self) -> &mut [CatalogOperation<'catalog, 'memory, 'resources, A>] {
        match self {
            Self::Inline(slot) => slot.as_mut_slice(),
            Self::Many(operations) => operations,
        }
    }
}

/// The prepared rows of one write, judged as a whole before the first effect.
struct Proposal<'write> {
    sides: CatalogSides<'write>,
    bounds: &'write ResourceBounds,
    intent: WriteIntent,
    recovered: &'write [NamespaceId],
    targets: &'write [NamespaceId],
    changes: PhysicalChanges,
    routes: RowDiff,
}

/// The successor root with its admitted storage, and the baseline losses the write deletes.
struct ProposedRoot<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    root: CatalogRoot,
    length: u64,
    losses: RowDiff,
    _workspace: MemoryReservation<'memory, 'resources, A>,
}

impl Proposal<'_> {
    /// Counts the stored catalogue, derives the successor root and admits the store the write leaves.
    fn admit<'memory, 'resources, A>(
        &self,
        writer: &impl StoreWriter,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), ProposedRoot<'memory, 'resources, A>>, JournalError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        tracing::debug!(
            phase = "physical usage census",
            "catalogue write phase entered"
        );
        let ControlFlow::Continue(stored_root) = measure_stored_root(writer, memory, checkpoint)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let ControlFlow::Continue(census) = measure_physical_rows(writer, memory, checkpoint)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        tracing::debug!(
            phase = "physical usage census",
            productions = census.productions,
            "catalogue write phase completed"
        );
        tracing::debug!(
            phase = "catalogue write admission",
            "catalogue write phase entered"
        );
        let workspace = memory.reserve(size_of::<CatalogRoot>() as u64);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let workspace = workspace.map_err(Into::<DerivedError>::into)?;
        let ControlFlow::Continue(losses) = baseline_losses(writer, self.recovered, checkpoint)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let rows = self.changes.rows.combined(self.routes)?.combined(losses)?;
        let non_attestation_added = subtract(rows.added, self.changes.attestations.added)?;
        let non_attestation_removed = subtract(rows.removed, self.changes.attestations.removed)?;
        let after = self.sides.after;
        let root = CatalogRoot {
            incarnation: after.incarnation,
            revision: after.revision,
            namespace_count: after.routed_namespace_count() as u64,
            cumulative_bytes: add(
                subtract(census.catalogue_bytes, non_attestation_removed)?,
                non_attestation_added,
            )?,
        };
        let ControlFlow::Continue(length) =
            length(&root, EmissionMode::Record, memory, checkpoint)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let ControlFlow::Continue(base) = root_base_length(&root, memory, checkpoint)? else {
            return Ok(ControlFlow::Break(()));
        };
        let successor = RootBytes {
            row: add(ROOT_KEY_BYTES, length)?,
            variable: length.checked_sub(base).ok_or(DerivedError::NonCanonical)?,
        };
        if self
            .admit_figures(
                &census,
                rows,
                [stored_root, successor],
                root.namespace_count,
                memory,
                checkpoint,
            )?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        // The row diff excludes the catalogue root. Report both sides of that
        // replacement separately so a completed publication can be reconciled
        // with the byte counts before and after reopening the store.
        tracing::debug!(
            phase = "catalogue write admission",
            non_root_rows_written = rows.written,
            non_root_rows_deleted = rows.deleted,
            non_root_bytes_added = rows.added,
            non_root_bytes_removed = rows.removed,
            previous_root_bytes = stored_root.row,
            successor_root_bytes = successor.row,
            "catalogue write phase completed"
        );
        Ok(ControlFlow::Continue(ProposedRoot {
            root,
            length,
            losses,
            _workspace: workspace,
        }))
    }

    /// Admits the measures of the store the write leaves against those of the store it found.
    fn admit_figures<A>(
        &self,
        census: &PhysicalCensus,
        rows: RowDiff,
        [stored_root, successor]: [RootBytes; 2],
        routed: u64,
        memory: &ScopedMemory<'_, A>,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<()>, JournalError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        let envelope = usage::Envelope::new()?;
        let previous_bytes = add(
            add(
                add(census.catalogue_bytes, census.attestation_bytes)?,
                census.layout_bytes,
            )?,
            stored_root.row,
        )?;
        let figures =
            memory.reserve((2 * size_of::<usage::Measures>() + size_of::<(u64, u64)>()) as u64);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _figures = figures.map_err(Into::<DerivedError>::into)?;
        let ControlFlow::Continue((lifecycle_before, reserve_before)) =
            lifecycle(self.sides.before, &envelope, memory, checkpoint)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let pre = usage::Measures {
            namespaces: census.productions,
            bytes: previous_bytes,
            lifecycle: add(lifecycle_before, stored_root.variable)?,
            reserve: add(reserve_before, envelope.root())?,
        };
        let ControlFlow::Continue((lifecycle_after, reserve_after)) =
            lifecycle(self.sides.after, &envelope, memory, checkpoint)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let post = usage::Measures {
            namespaces: add(
                subtract(census.productions, self.changes.productions_removed)?,
                self.changes.productions_added,
            )?,
            bytes: add(
                subtract(
                    add(subtract(previous_bytes, rows.removed)?, rows.added)?,
                    stored_root.row,
                )?,
                successor.row,
            )?,
            lifecycle: add(lifecycle_after, successor.variable)?,
            reserve: add(reserve_after, envelope.root())?,
        };
        super::super::admit_write(self.intent, self.bounds, &pre, &post)?;
        if self.intent.kind == WriteKind::Mandatory {
            return require_reserves(
                self.sides.after,
                self.targets,
                &envelope,
                routed,
                memory,
                checkpoint,
            );
        }
        Ok(ControlFlow::Continue(()))
    }

    /// Stages the prepared rows and the successor root, and requires the effects the proposal announced.
    fn stage<A>(
        &self,
        writer: &mut impl StoreWriter,
        proposed: &ProposedRoot<'_, '_, A>,
        operations: &mut PreparedOperations<'_, '_, '_, A>,
        memory: &ScopedMemory<'_, A>,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<()>, JournalError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        tracing::debug!(
            phase = "catalogue row staging",
            "catalogue write phase entered"
        );
        let ControlFlow::Continue(routes) =
            stage_operations(writer, self.sides, self.targets, operations, checkpoint)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if routes != self.routes {
            return Err(row_failure(CatalogWriteError::Routes {
                expected: self.routes,
                actual: routes,
            })
            .into());
        }
        let ControlFlow::Continue(losses) =
            remove_baseline_losses(writer, self.recovered, checkpoint)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if losses != proposed.losses {
            return Err(row_failure(CatalogWriteError::Recoveries {
                expected: proposed.losses,
                actual: losses,
            })
            .into());
        }
        if stage_root(writer, &proposed.root, proposed.length, memory, checkpoint)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        tracing::debug!(
            phase = "catalogue row staging",
            "catalogue write phase completed"
        );
        Ok(ControlFlow::Continue(()))
    }
}

/// Bytes of a root row, and those its counters take beyond their minimum.
#[derive(Clone, Copy, Default)]
struct RootBytes {
    row: u64,
    variable: u64,
}

/// Bytes of the key the catalogue root is stored under.
const ROOT_KEY_BYTES: u64 = DERIVED_CATALOG_KEY.len() as u64;

/// The stored catalogue and the proposed one.
#[derive(Clone, Copy)]
struct CatalogSides<'catalog> {
    before: &'catalog DerivedCatalog,
    after: &'catalog DerivedCatalog,
}

impl CatalogSides<'_> {
    /// Route row a change of `namespace` writes or deletes.
    fn route_change(self, namespace: &NamespaceId) -> RowDiff {
        let routed = self.before.namespaces.contains_key(namespace);
        if !routed {
            RowDiff {
                written: 1,
                added: super::super::route_bytes_of(*namespace),
                ..RowDiff::default()
            }
        } else if !self.after.namespaces.contains_key(namespace) {
            RowDiff {
                deleted: 1,
                removed: super::super::route_bytes_of(*namespace),
                ..RowDiff::default()
            }
        } else {
            RowDiff::default()
        }
    }
}

/// Number of namespaces the write reaches: the changed ones and the `forced` one.
fn count_targets(
    sides: CatalogSides<'_>,
    forced: Option<NamespaceId>,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), usize>, JournalError> {
    fn next(count: usize) -> Result<usize, DerivedError> {
        count
            .checked_add(1)
            .ok_or(DerivedError::AccountingOverflow {
                current: u64::try_from(count).unwrap_or(u64::MAX),
                additional: 1,
            })
    }

    let mut count = 0_usize;
    let mut forced_changed = false;
    tracing::debug!(
        phase = "changed namespace count",
        "catalogue write phase entered"
    );
    if super::changed_namespaces::visit_changed_namespaces(
        sides.before,
        sides.after,
        checkpoint,
        |namespace| {
            forced_changed |= forced == Some(namespace);
            count = next(count)?;
            Ok(())
        },
    )?
    .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    if forced.is_some() && !forced_changed {
        count = next(count)?;
    }
    tracing::debug!(
        phase = "changed namespace count",
        count,
        "catalogue write phase completed"
    );
    Ok(ControlFlow::Continue(count))
}

/// The `count` namespaces the write reaches, in catalogue order.
fn collect_targets(
    sides: CatalogSides<'_>,
    forced: Option<NamespaceId>,
    count: usize,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), Vec<NamespaceId>>, JournalError> {
    let mut targets = Vec::new();
    targets
        .try_reserve_exact(count)
        .map_err(|source| DerivedError::CatalogPlanAllocation { source })?;
    let mut pending = forced;
    tracing::debug!(
        phase = "changed namespace collection",
        "catalogue write phase entered"
    );
    if super::changed_namespaces::visit_changed_namespaces(
        sides.before,
        sides.after,
        checkpoint,
        |namespace| {
            if let Some(target) = pending.take_if(|target| *target <= namespace)
                && target != namespace
            {
                targets.push(target);
            }
            targets.push(namespace);
            Ok(())
        },
    )?
    .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    targets.extend(pending);
    tracing::debug!(
        phase = "changed namespace collection",
        count = targets.len(),
        "catalogue write phase completed"
    );
    Ok(ControlFlow::Continue(targets))
}

/// Admits every target and resolves the tables of the family that holds or receives it.
fn prepare_tables<'memory, 'resources, A>(
    writer: &impl StoreWriter,
    sides: CatalogSides<'_>,
    bounds: &ResourceBounds,
    targets: &[NamespaceId],
    tables: &mut Vec<ScopedFamilyTables<'memory, 'resources, A>>,
    memory: &'memory ScopedMemory<'resources, A>,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<()>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    tracing::debug!(
        phase = "family table preparation",
        "catalogue write phase entered"
    );
    for namespace in targets {
        sides.before.require_metadata_verified(*namespace)?;
        if let Some(held) = sides.after.namespaces.get(namespace) {
            super::super::admit_namespace(*namespace, held, bounds)?;
        }
        let generation = if sides.before.namespaces.contains_key(namespace) {
            super::super::namespace_generation(writer, *namespace)?
        } else {
            super::super::selected_generation(writer)?
        };
        let mut checked = || crate::derived::checked_checkpoint(checkpoint);
        let ControlFlow::Continue(owned) =
            ScopedFamilyTables::read_until(generation, memory, &mut checked)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        tables.push(owned);
        if let Some(owned) = tables.last_mut() {
            owned.retire_inline_frame();
        }
    }
    tracing::debug!(
        phase = "family table preparation",
        count = tables.len(),
        "catalogue write phase completed"
    );
    Ok(ControlFlow::Continue(()))
}

/// Prepares the change or the removal of one target, without effects.
fn prepare_operation<'catalog, 'memory, 'resources, A>(
    writer: &impl StoreWriter,
    sides: CatalogSides<'catalog>,
    (namespace, tables): (NamespaceId, &'memory FamilyTables),
    publication: Option<(NamespaceId, &'catalog RunAttestation)>,
    memory: &'memory ScopedMemory<'resources, A>,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), CatalogOperation<'catalog, 'memory, 'resources, A>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let Some(held) = sides.after.namespaces.get(&namespace) else {
        return Ok(PreparedNamespaceRemoval::prepare(
            writer, tables, namespace, memory, checkpoint,
        )?
        .map_continue(CatalogOperation::Remove));
    };
    let previous = sides.before.namespaces.get(&namespace);
    let attestation = publication
        .filter(|(target, _)| *target == namespace)
        .map(|(_, value)| value);
    let producing =
        previous.is_none_or(|previous| !same_production(previous, held)) || attestation.is_some();
    let candidate = producing
        .then(|| NamespaceCandidate::from_catalog(namespace, held))
        .transpose()?;
    let baseline = if held.read_revision().is_none()
        || matches!(
            held.state(),
            NamespaceState::Pending {
                cause: PendingCause::BaselineUnavailable { .. }
            }
        ) {
        None
    } else {
        held.confirmed_content_digest()
    };
    let change = NamespaceChange::builder()
        .namespace(namespace)
        .tables(tables)
        .maybe_candidate(candidate)
        .maybe_attestation(attestation)
        .state(held.state())
        .maybe_confirmed_digest(baseline)
        .build();
    Ok(
        PreparedNamespaceChange::prepare_catalog(writer, &change, memory, checkpoint)?
            .map_continue(CatalogOperation::Change),
    )
}

/// Bytes of the stored root, zero without a root.
fn measure_stored_root<A>(
    writer: &impl StoreWriter,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), RootBytes>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let previous_root = {
        let checkpoint = RefCell::new(&mut *checkpoint);
        ReservedCatalogRoot::read_optional_with_size(writer, memory, &|| checkpoint.borrow_mut()())
    }?;
    let ControlFlow::Continue(stored) = previous_root else {
        return Ok(ControlFlow::Break(()));
    };
    let measured = match stored {
        Some((stored, bytes)) => {
            let ControlFlow::Continue(base) = root_base_length(stored.root(), memory, checkpoint)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            let variable = bytes
                .checked_sub(add(ROOT_KEY_BYTES, base)?)
                .ok_or(DerivedError::NonCanonical)?;
            RootBytes {
                row: bytes,
                variable,
            }
        }
        None => RootBytes::default(),
    };
    tracing::debug!(
        retained_bytes = memory.retained_bytes(),
        "previous catalogue root measured"
    );
    Ok(ControlFlow::Continue(measured))
}

/// Rows of the stored catalogue as one physical walk counts them.
struct PhysicalCensus {
    catalogue_bytes: u64,
    attestation_bytes: u64,
    layout_bytes: u64,
    productions: u64,
}

fn measure_physical_rows<A>(
    writer: &impl StoreWriter,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), PhysicalCensus>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let mut census_checkpoint = || crate::derived::checked_checkpoint(checkpoint);
    let ControlFlow::Continue(directory) =
        ScopedFamilyDirectory::read(writer, memory, &mut census_checkpoint)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let view = directory.view();
    let ControlFlow::Continue(totals) =
        usage::recounted_totals(writer, &view, &[], memory, &mut census_checkpoint)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    tracing::debug!(
        retained_bytes = memory.retained_bytes(),
        "physical catalogue rows measured"
    );
    let ControlFlow::Continue(attestation_bytes) =
        usage::attestation_bytes(writer, &view, memory, &mut census_checkpoint)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    tracing::debug!(
        retained_bytes = memory.retained_bytes(),
        "physical catalogue attestations measured"
    );
    let ControlFlow::Continue(layout_bytes) =
        usage::layout_bytes(writer, &view, memory, &mut census_checkpoint)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let ControlFlow::Continue(counted) =
        super::super::ReservedProductionCount::read(writer, &view, memory, checkpoint)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    Ok(ControlFlow::Continue(PhysicalCensus {
        catalogue_bytes: totals.cumulative_bytes,
        attestation_bytes,
        layout_bytes,
        productions: counted.count(),
    }))
}

/// The recovered namespaces, each one once.
fn distinct(recovered: &[NamespaceId]) -> impl Iterator<Item = &NamespaceId> {
    recovered
        .iter()
        .enumerate()
        .filter_map(|(index, namespace)| {
            (!recovered
                .iter()
                .take(index)
                .any(|earlier| earlier == namespace))
            .then_some(namespace)
        })
}

/// Baseline loss rows the recovery of `recovered` deletes.
fn baseline_losses(
    writer: &impl StoreWriter,
    recovered: &[NamespaceId],
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), RowDiff>, JournalError> {
    let mut losses = RowDiff::default();
    for namespace in distinct(recovered) {
        if crate::derived::checked_checkpoint(&mut *checkpoint)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if let Some(removed) =
            super::super::generation::baseline_losses::baseline_loss_row_bytes(writer, *namespace)?
        {
            losses = losses.combined(RowDiff {
                deleted: 1,
                removed,
                ..RowDiff::default()
            })?;
        }
    }
    Ok(ControlFlow::Continue(losses))
}

/// Deletes the baseline loss rows of `recovered` and returns what it deleted.
fn remove_baseline_losses(
    writer: &mut impl StoreWriter,
    recovered: &[NamespaceId],
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), RowDiff>, JournalError> {
    let mut losses = RowDiff::default();
    for namespace in distinct(recovered) {
        if crate::derived::checked_checkpoint(&mut *checkpoint)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let removed = super::super::remove_baseline_loss(writer, *namespace)?;
        losses = losses.combined(RowDiff {
            deleted: u64::from(removed != 0),
            removed,
            ..RowDiff::default()
        })?;
    }
    Ok(ControlFlow::Continue(losses))
}

/// Refuses a target whose lifecycle figures exceed the reserve a mandatory write relies on.
fn require_reserves(
    after: &DerivedCatalog,
    targets: &[NamespaceId],
    envelope: &usage::Envelope,
    routed: u64,
    memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<()>, JournalError> {
    for namespace in targets {
        if let Some(held) = after.namespaces.get(namespace)
            && envelope
                .with_figure(held.header(), routed, memory, checkpoint, |figure| {
                    figure
                        .require_within_reserve(*namespace)
                        .map_err(Into::into)
                })?
                .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
    }
    Ok(ControlFlow::Continue(()))
}

/// Stages every prepared operation with its route and returns the route rows it wrote and deleted.
fn stage_operations<A>(
    writer: &mut impl StoreWriter,
    sides: CatalogSides<'_>,
    targets: &[NamespaceId],
    operations: &mut PreparedOperations<'_, '_, '_, A>,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), RowDiff>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let mut routes = RowDiff::default();
    for (namespace, operation) in targets.iter().zip(operations.as_mut_slice()) {
        if !sides.before.namespaces.contains_key(namespace) {
            let added = super::super::create_route(writer, *namespace)?;
            routes = routes.combined(RowDiff {
                written: u64::from(added != 0),
                added,
                ..RowDiff::default()
            })?;
        }
        if operation.stage(writer, checkpoint)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if !sides.after.namespaces.contains_key(namespace) {
            let removed = super::super::remove_route(writer, *namespace)?;
            routes = routes.combined(RowDiff {
                deleted: u64::from(removed != 0),
                removed,
                ..RowDiff::default()
            })?;
        }
        if crate::derived::checked_checkpoint(&mut *checkpoint)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
    }
    Ok(ControlFlow::Continue(routes))
}

fn allocation_bytes<A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized>(
    count: usize,
    width: usize,
    admission: &A,
) -> Result<u64, DerivedError> {
    use precision_resource_bounds::{ResourceBound, ResourceBoundError};
    let (multiplicand, multiplier) = (count as u64, width as u64);
    multiplicand
        .checked_mul(multiplier)
        .ok_or_else(|| {
            admission.resource_refusal(ResourceBoundError::MultiplicationOverflow {
                bound: ResourceBound::PassMemory,
                multiplicand,
                multiplier,
                maximum: u64::MAX,
            })
        })
        .map_err(Into::into)
}

fn lifecycle(
    catalog: &DerivedCatalog,
    envelope: &usage::Envelope,
    memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), (u64, u64)>, JournalError> {
    let (mut lifecycle, mut reserve) = (0, 0);
    let routed = catalog.routed_namespace_count() as u64;
    for (namespace, held) in &catalog.namespaces {
        if catalog.metadata_unverified(*namespace) {
            continue;
        }
        if envelope
            .with_figure(held.header(), routed, memory, checkpoint, |figure| {
                lifecycle = add(lifecycle, figure.slot)?;
                reserve = add(reserve, figure.effective())?;
                Ok(())
            })?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
    }
    Ok(ControlFlow::Continue((lifecycle, reserve)))
}

fn same_production(before: &CatalogNamespace, after: &CatalogNamespace) -> bool {
    let (before, after) = (before.header(), after.header());
    before.recipe == after.recipe
        && before.read_revision == after.read_revision
        && before.mapping == after.mapping
        && before.evidence == after.evidence
        && before.bytes == after.bytes
        && before.memory == after.memory
        && before.counts == after.counts
        && before.content_digest == after.content_digest
}

fn subtract(current: u64, removed: u64) -> Result<u64, DerivedError> {
    current
        .checked_sub(removed)
        .ok_or(DerivedError::AccountingOverflow {
            current,
            additional: removed,
        })
}

fn root_base_length<A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized>(
    root: &CatalogRoot,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), u64>, JournalError> {
    let base_workspace = memory.reserve(size_of::<CatalogRoot>() as u64);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _base_workspace = base_workspace.map_err(Into::<DerivedError>::into)?;
    length(
        &root.without_counters(),
        EmissionMode::Record,
        memory,
        checkpoint,
    )
}

fn stage_root<A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized>(
    writer: &mut impl StoreWriter,
    root: &CatalogRoot,
    length: u64,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<()>, JournalError> {
    use crate::derived::storage::emission::{CanonicalEmissionError, emit};
    use crate::derived::storage::reserved_fill_sink::ReservedFillSink;
    use precision_store::ReserveError;
    let staging = memory.reserve(length);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _staging = staging.map_err(Into::<DerivedError>::into)?;
    let capacity = usize::try_from(length).map_err(row_failure)?;
    writer
        .reserve(
            super::super::selected_tables(writer)?.catalog()?,
            DERIVED_CATALOG_KEY,
            capacity,
            |fill| {
                emit(
                    root,
                    EmissionMode::Record,
                    &mut ReservedFillSink::new(fill),
                    checkpoint,
                )
                .map_err(CanonicalEmissionError::into_journal)
            },
        )
        .map_err(|cause| match cause {
            ReserveError::Emitter(cause) => cause,
            ReserveError::Fill(cause) => JournalError::Reservation(ReserveError::Fill(cause)),
            ReserveError::Store(cause) => JournalError::Store(cause),
        })
}
