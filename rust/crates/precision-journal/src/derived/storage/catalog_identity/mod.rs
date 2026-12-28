//! Canonical view identity from one admitted catalogue census.

mod budget;
mod projection;
#[cfg(test)]
mod tests;

pub(crate) use budget::{CensusBudget, CensusCharges};
pub(crate) use projection::catalog_projection;

use std::ops::ControlFlow;

use precision_binary_model::InputIdentity;
use precision_claims::{NamespaceId, SelectedAnalysisSet};
use precision_resource_bounds::{MemoryReservation, ResourceBounds, ScopedMemory};
use precision_store::StoreRead;

use super::catalog_root::{CompactCatalogRoot, ReservedCatalogRoot, SmallCatalogRoot};
use super::catalog_view::CensusExtent;
use super::opening_outcomes::ScopedCatalogueOutcomes;
use super::{CatalogRoot, FamilyTables, NamespaceUnverified};
use crate::constants::STATE_TABLE;
use crate::derived::view_identity::{
    CensusIdentityHash, check_retained_selection, emit_retained_scope, finish_retained_census,
    retain_checked_scope,
};
use crate::schema::NamespaceRoute;
use crate::{DerivedError, JournalError};

type OutcomeProgress = Result<ControlFlow<()>, JournalError>;
type CensusView<Root> = (Root, InputIdentity, Option<SoleMetadata>);
type RetainedView<'memory, 'resources, A> = (
    InputIdentity,
    MemoryReservation<'memory, 'resources, A>,
    Option<SoleMetadata>,
);

/// A validated census root with its original debit still attached.
pub(crate) struct CensusCatalogRoot<
    'memory,
    'resources,
    A: precision_resource_bounds::ResourceAdmission + ?Sized,
> {
    custody: RootCustody<'memory, 'resources, A>,
}

enum RootCustody<'memory, 'resources, A: precision_resource_bounds::ResourceAdmission + ?Sized> {
    Small(SmallCatalogRoot<'memory, 'resources, A>),
    Compact(CompactCatalogRoot<'memory>),
    Original(ReservedCatalogRoot<'memory, 'resources, A>),
}

/// Verified metadata of the single route proved by the compact immutable census.
#[derive(Clone, Copy)]
pub(crate) struct SoleMetadata(());

impl<A: precision_resource_bounds::ResourceAdmission + ?Sized> CensusCatalogRoot<'_, '_, A> {
    pub(crate) const fn incarnation(&self) -> InputIdentity {
        match &self.custody {
            RootCustody::Small(root) => root.incarnation(),
            RootCustody::Compact(root) => root.root().incarnation,
            RootCustody::Original(root) => root.root().incarnation,
        }
    }

    pub(crate) const fn revision(&self) -> crate::Sequence {
        match &self.custody {
            RootCustody::Small(root) => root.revision(),
            RootCustody::Compact(root) => root.root().revision,
            RootCustody::Original(root) => root.root().revision,
        }
    }

    const fn namespace_count(&self) -> u64 {
        match &self.custody {
            RootCustody::Small(root) => root.namespace_count(),
            RootCustody::Compact(root) => root.root().namespace_count,
            RootCustody::Original(root) => root.root().namespace_count,
        }
    }

    pub(super) fn into_inner(self) -> Result<ControlFlow<(), CatalogRoot>, JournalError>
    where
        A::Error: Into<DerivedError>,
    {
        match self.custody {
            RootCustody::Small(root) => root.into_inner(),
            RootCustody::Compact(root) => Ok(ControlFlow::Continue(root.into_inner())),
            RootCustody::Original(root) => Ok(ControlFlow::Continue(root.into_inner())),
        }
    }
}

/// Current root and canonical selection/outcome identity without retained outcome rows.
///
/// # Errors
/// Original census, source, storage, admission or canonical emission refusal.
pub(crate) fn read_catalog_identity(
    reader: &impl StoreRead,
    selected: &SelectedAnalysisSet,
    bounds: &ResourceBounds,
) -> Result<ControlFlow<(), CensusView<CatalogRoot>>, JournalError> {
    let memory = ScopedMemory::new(bounds);
    let budget = CensusBudget::new(bounds, &memory);
    let census = ScopedMemory::new(&budget);
    let ControlFlow::Continue(projected) = catalog_projection(
        reader,
        selected,
        &census,
        &|| Ok(()),
        None::<&mut fn(NamespaceUnverified) -> OutcomeProgress>,
    )?
    else {
        return Ok(ControlFlow::Break(()));
    };
    projected.into_identity()
}

/// Explicit streaming census used to check active hash and callback custody.
///
/// # Errors
/// The first source/callback error, otherwise the original canonical emission refusal.
#[cfg(test)]
pub(super) fn census_identity_in<'memory, 'resources, A>(
    reader: &impl StoreRead,
    selected: &SelectedAnalysisSet,
    memory: &'memory ScopedMemory<'resources, A>,
    mut outcome: impl FnMut(NamespaceUnverified) -> Result<ControlFlow<()>, JournalError>,
    mut visit: impl FnMut(NamespaceId, &FamilyTables) -> Result<ControlFlow<()>, JournalError>,
) -> Result<ControlFlow<(), (CensusCatalogRoot<'memory, 'resources, A>, InputIdentity)>, JournalError>
where
    A: precision_resource_bounds::ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let mut held = crate::derived::IsolationBuffer::new(memory);
    Ok(census_identity_with_plan(
        reader,
        selected,
        memory,
        &|| Ok(()),
        false,
        &mut Some(&mut outcome),
        &mut |namespace, tables, verified| {
            if verified {
                visit(namespace, tables)
            } else {
                held.push_checked(namespace)
            }
        },
    )?
    .map_continue(|(root, view, _)| (root, view)))
}

fn census_identity_with_plan<'memory, 'resources, A>(
    reader: &impl StoreRead,
    selected: &SelectedAnalysisSet,
    memory: &'memory ScopedMemory<'resources, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    allow_retained: bool,
    outcome: &mut Option<&mut impl FnMut(NamespaceUnverified) -> OutcomeProgress>,
    visit: &mut impl FnMut(NamespaceId, &FamilyTables, bool) -> OutcomeProgress,
) -> Result<ControlFlow<(), CensusView<CensusCatalogRoot<'memory, 'resources, A>>>, JournalError>
where
    A: precision_resource_bounds::ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if crate::derived::checked_checkpoint(&mut || checkpoint())?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let ControlFlow::Continue(root) =
        ReservedCatalogRoot::read_stored_checked(reader, memory, checkpoint)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    if crate::derived::checked_checkpoint(&mut || checkpoint())?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let namespace_count = root.root().namespace_count;
    let root = retain_root(root, allow_retained);
    if namespace_count != 1 && reader.has_stable_read_view() {
        // The figure of a held header depends on the memory beside it, and the view binds that figure.
        // No reader keeps the root during the walk, so every reader of one view identifies it alike.
        drop(root);
        let ControlFlow::Continue(view) = hash_streaming_catalogue(
            reader,
            (selected, namespace_count),
            memory,
            checkpoint,
            false,
            outcome,
            visit,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        return Ok(
            replay_census_root(reader, memory, checkpoint)?.map_continue(|root| (root, view, None))
        );
    }
    if !allow_retained || !reader.has_stable_read_view() {
        return Ok(hash_streaming_catalogue(
            reader,
            (selected, namespace_count),
            memory,
            checkpoint,
            false,
            outcome,
            visit,
        )?
        .map_continue(|view| (root, view, None)));
    }

    let ControlFlow::Continue(retained) = collect_single_catalogue(
        reader,
        selected,
        namespace_count,
        memory,
        checkpoint,
        outcome,
        visit,
    )?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let Some(retained) = retained else {
        return Ok(hash_streaming_catalogue(
            reader,
            (selected, namespace_count),
            memory,
            checkpoint,
            true,
            outcome,
            visit,
        )?
        .map_continue(|view| (root, view, None)));
    };
    if outcome.is_none() && !retained.is_empty() {
        // The completed census established the count and route ownership.
        // A direct revision can replay the same immutable root after hashing.
        drop(root);
        let ControlFlow::Continue((view, _identity, metadata)) =
            hash_retained(selected, memory, checkpoint, retained)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        return Ok(replay_census_root(reader, memory, checkpoint)?
            .map_continue(|root| (root, view, metadata)));
    }
    Ok(hash_retained(selected, memory, checkpoint, retained)?
        .map_continue(|(view, _identity, metadata)| (root, view, metadata)))
}

fn replay_census_root<'memory, 'resources, A>(
    reader: &impl StoreRead,
    memory: &'memory ScopedMemory<'resources, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), CensusCatalogRoot<'memory, 'resources, A>>, JournalError>
where
    A: precision_resource_bounds::ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let loaded = match ReservedCatalogRoot::replay_verified_literal(reader, memory)? {
        ControlFlow::Break(()) => ControlFlow::Break(()),
        ControlFlow::Continue(Some(root)) => ControlFlow::Continue(root),
        ControlFlow::Continue(None) => {
            ReservedCatalogRoot::read_stored_checked(reader, memory, checkpoint)?
        }
    };
    Ok(loaded.map_continue(|root| retain_root(root, true)))
}

fn retain_root<'memory, 'resources, A>(
    root: ReservedCatalogRoot<'memory, 'resources, A>,
    pack: bool,
) -> CensusCatalogRoot<'memory, 'resources, A>
where
    A: precision_resource_bounds::ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let root = if pack {
        match root.into_small_census() {
            Ok(root) => {
                return CensusCatalogRoot {
                    custody: RootCustody::Small(root),
                };
            }
            Err(root) => root,
        }
    } else {
        root
    };
    let custody = match root.into_compact_census() {
        Ok(root) => RootCustody::Compact(root),
        Err(root) => RootCustody::Original(root),
    };
    CensusCatalogRoot { custody }
}

fn collect_single_catalogue<'memory, 'resources, A>(
    reader: &impl StoreRead,
    selected: &SelectedAnalysisSet,
    namespace_count: u64,
    memory: &'memory ScopedMemory<'resources, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    outcome: &mut Option<&mut impl FnMut(NamespaceUnverified) -> OutcomeProgress>,
    visit: &mut impl FnMut(NamespaceId, &FamilyTables, bool) -> OutcomeProgress,
) -> Result<ControlFlow<(), Option<ScopedCatalogueOutcomes<'memory, 'resources, A>>>, JournalError>
where
    A: precision_resource_bounds::ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let mut retained = ScopedCatalogueOutcomes::new();
    let single = {
        let mut census = |residency: &mut MemoryReservation<'memory, 'resources, A>| {
            super::catalog_view::drain_admitted_namespace_scopes(
                reader,
                CensusExtent {
                    namespaces: namespace_count,
                    started: true,
                },
                memory,
                residency,
                checkpoint,
                |namespace, scopes| {
                    for scope in scopes {
                        if let Some(observer) = outcome.as_deref_mut() {
                            let expanded = memory.reserve(size_of::<NamespaceUnverified>() as u64);
                            if crate::derived::projection_entry()?.is_break() {
                                return Ok(ControlFlow::Break(()));
                            }
                            let _expanded = expanded.map_err(Into::<DerivedError>::into)?;
                            if observer(scope.with_namespace(*namespace))?.is_break() {
                                return Ok(ControlFlow::Break(()));
                            }
                        }
                        let (_, limit, figure) = scope.fields();
                        if retain_checked_scope(limit, figure, checkpoint, || {
                            retained.retain_scopes(memory, *namespace, std::slice::from_ref(scope))
                        })?
                        .is_break()
                        {
                            return Ok(ControlFlow::Break(()));
                        }
                    }
                    Ok(ControlFlow::Continue(()))
                },
                &mut *visit,
            )
        };
        let grant = memory.reserve(size_of_val(&census) as u64);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let mut grant = grant.map_err(Into::<DerivedError>::into)?;
        if check_retained_selection(selected, memory, checkpoint, &mut grant)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        // Root counts alone do not select the compact census. The selection
        // and first traversal checkpoint must precede even this topology read.
        checkpoint()?;
        let ControlFlow::Continue(single) = stable_single_route(reader, memory)? else {
            return Ok(ControlFlow::Break(()));
        };
        if single
            && !matches!(
                census(&mut grant)?,
                ControlFlow::Continue(ControlFlow::Continue(()))
            )
        {
            return Ok(ControlFlow::Break(()));
        }
        single
    };
    if !single {
        return Ok(ControlFlow::Continue(None));
    }

    // The completed census no longer holds its route or source frames.
    retained.order();
    Ok(ControlFlow::Continue(Some(retained)))
}

fn hash_retained<'memory, 'resources, A>(
    selected: &SelectedAnalysisSet,
    memory: &'memory ScopedMemory<'resources, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    retained: ScopedCatalogueOutcomes<'memory, 'resources, A>,
) -> Result<ControlFlow<(), RetainedView<'memory, 'resources, A>>, JournalError>
where
    A: precision_resource_bounds::ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let hashed = finish_retained_census(
        selected,
        memory,
        checkpoint,
        !retained.is_empty(),
        |hash, frame| {
            let mut any = false;
            retained.visit_fields(memory, |namespace, operation, limit, figure| {
                if any {
                    hash.update(b",");
                }
                any = true;
                emit_retained_scope(namespace, operation, limit, figure, hash, frame)
            })
        },
    )?;
    Ok(hashed.map_continue(move |(view, reservation)| {
        let metadata = retained.metadata_verified().then_some(SoleMetadata(()));
        drop(retained);
        (view, reservation, metadata)
    }))
}

/// Proves that the same immutable view has exactly one route before using the compact plan.
fn stable_single_route<A>(
    reader: &impl StoreRead,
    memory: &ScopedMemory<'_, A>,
) -> Result<ControlFlow<(), bool>, JournalError>
where
    A: precision_resource_bounds::ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    const PREFIX: &[u8; NamespaceRoute::PREFIX.len()] =
        NamespaceRoute::PREFIX.first_chunk().unwrap();
    let bytes = (size_of::<[bool; 2]>()
        + PREFIX.len()
        + size_of::<(&mut bool, &mut bool)>()
        + size_of::<(std::ops::Bound<&[u8]>, std::ops::Bound<&[u8]>)>()
        + size_of::<MemoryReservation<'_, '_, A>>()
        + size_of::<Result<precision_store::VisitOutcome, precision_store::StoreError>>())
        as u64;
    let admission = memory.reserve(bytes);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _admission = admission.map_err(Into::<DerivedError>::into)?;
    let mut seen = false;
    let mut another_or_invalid = false;
    let visited = super::prepared_range::with_prefix(PREFIX, |(start, end)| {
        reader.visit_range(STATE_TABLE, start, end, &mut |key, _| {
            if seen || NamespaceRoute::namespace_key_of(key).is_none() {
                another_or_invalid = true;
                return ControlFlow::Break(());
            }
            seen = true;
            ControlFlow::Continue(())
        })
    });
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    visited?;
    Ok(ControlFlow::Continue(seen && !another_or_invalid))
}

fn hash_streaming_catalogue<A>(
    reader: &impl StoreRead,
    (selected, namespace_count): (&SelectedAnalysisSet, u64),
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    started: bool,
    outcome: &mut Option<&mut impl FnMut(NamespaceUnverified) -> OutcomeProgress>,
    visit: &mut impl FnMut(NamespaceId, &FamilyTables, bool) -> OutcomeProgress,
) -> Result<ControlFlow<(), InputIdentity>, JournalError>
where
    A: precision_resource_bounds::ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let callback_bytes = (size_of::<&mut ()>() + size_of::<&mut ()>() + size_of::<u64>()) as u64;
    let ControlFlow::Continue(hash) =
        CensusIdentityHash::begin(selected, memory, checkpoint, callback_bytes, started)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    hash.finish(
        selected,
        memory,
        checkpoint,
        callback_bytes,
        move |residency, emit| {
            let walked = if let Some(observer) = outcome.as_deref_mut() {
                super::catalog_view::visit_admitted_namespace_rows_with_checkpoint(
                    reader,
                    CensusExtent {
                        namespaces: namespace_count,
                        started,
                    },
                    memory,
                    residency,
                    checkpoint,
                    |entry| {
                        if observer(entry)?.is_break() {
                            return Ok(ControlFlow::Break(()));
                        }
                        emit(&entry.namespace, entry.operation, entry.limit, entry.figure)
                    },
                    &mut *visit,
                )?
            } else {
                super::catalog_view::drain_admitted_namespace_scopes(
                    reader,
                    CensusExtent {
                        namespaces: namespace_count,
                        started,
                    },
                    memory,
                    residency,
                    checkpoint,
                    |namespace, scopes| {
                        for scope in scopes {
                            let (operation, limit, figure) = scope.fields();
                            if emit(namespace, operation, limit, figure)?.is_break() {
                                return Ok(ControlFlow::Break(()));
                            }
                        }
                        Ok(ControlFlow::Continue(()))
                    },
                    &mut *visit,
                )?
            };
            Ok(match walked {
                ControlFlow::Continue(ControlFlow::Continue(())) => ControlFlow::Continue(()),
                ControlFlow::Continue(ControlFlow::Break(())) | ControlFlow::Break(()) => {
                    ControlFlow::Break(())
                }
            })
        },
    )
}
