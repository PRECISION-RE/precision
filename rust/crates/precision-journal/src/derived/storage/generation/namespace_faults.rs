//! Namespace faults: damage the routes and the key grammar attribute to one namespace.
//!
//! A namespace is attributed when its route names a family, its header key spells it and the damage is found in
//! rows that key or name it: its header, its item rows, or the index rows that carry its digest. The traversal reads
//! every routed namespace on its own, so one damaged namespace never hides another, and it never nominates a culprit
//! from a count or a total. The index tables are streamed once; each row is checked against the item rows of the
//! namespace it names by point lookups, so no table is grouped in memory.

use std::cell::RefCell;
use std::num::NonZeroUsize;
use std::ops::ControlFlow;

use precision_claims::NamespaceId;
use precision_resource_bounds::ResourceAdmission;
#[cfg(test)]
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_store::StoreRead;

use super::routes::{require_route_header, visit_routes};
use super::{
    ActiveFamilies, FenceRecord, Fences, ScopedFences, element_namespace, owner_namespace,
};
use crate::JournalError;
use crate::derived::storage::NamespaceUnverified;
use crate::derived::storage::cursor::namespace_of_key;
use crate::derived::storage::editions::{IndexPartition, IndexSourceVerification};
use crate::derived::storage::prepared_range::{PreparedRow, visit_raw_shapes};
use crate::derived::storage::verify::verify_namespace_source;
use crate::derived::{DerivedError, FamilyTables, IsolationBuffer, IsolationItems};
use crate::schema::FamilyGeneration;

mod routed_namespace;
use routed_namespace::RoutedNamespace;

/// A namespace whose rows in one family are damaged, with the refusal that showed it.
#[derive(Debug, Clone)]
pub struct NamespaceFencing {
    /// The namespace whose rows are fenced.
    pub namespace: NamespaceId,
    /// The family that holds the fenced rows.
    pub generation: FamilyGeneration,
    /// The first refusal reading the namespace raised, with its source chain intact.
    pub cause: super::IsolationCause,
}

/// The namespaces whose own rows are damaged, in the families other than `skip`.
///
/// Returns nothing when any index row names a namespace that is neither routed to its family nor fenced in it: that
/// row has no owner, so no single namespace can be blamed and the damage is not this boundary's.
///
/// # Errors
///
/// The refusals of the family and route reads, and the store errors of the scans.
/// Pass memory that is too small to check a namespace is an outcome of that namespace, neither damage nor an error.
pub(crate) fn scan_namespace_faults<A>(
    reader: &impl StoreRead,
    skip: &[FamilyGeneration],
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), IsolationItems<NamespaceFencing>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let families = ActiveFamilies::read(reader)?;
    let ControlFlow::Continue(fence_index) = ScopedFences::read(reader, memory, checkpoint)? else {
        return Ok(ControlFlow::Break(()));
    };
    let fence_view = fence_index.view();
    let ControlFlow::Continue(mut routed) =
        routed_namespaces(reader, &families, skip, memory, checkpoint)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let mut damaged = IsolationBuffer::new(memory);
    for tables in &families {
        if skip.contains(&tables.generation()) {
            continue;
        }
        let ControlFlow::Continue(indexes_owned) = check_index_rows(
            reader,
            tables,
            &mut routed.entries,
            &fence_view,
            &mut damaged,
            memory,
            checkpoint,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if !indexes_owned {
            return IsolationBuffer::new(memory)
                .into_owned()
                .map(ControlFlow::Continue);
        }
        for route in &mut routed.entries {
            if route.generation != tables.generation() || route.damage.is_some() {
                continue;
            }
            let checkpoint_refused = std::cell::Cell::new(false);
            let checkpoint_frame = memory.reserve(size_of_val(&checkpoint_refused) as u64);
            if crate::derived::projection_entry()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            let _checkpoint_frame = checkpoint_frame.map_err(Into::<DerivedError>::into)?;
            let outcome = verify_namespace_source(reader, tables, route.namespace, memory, &|| {
                let result = checkpoint();
                if result.is_err() {
                    checkpoint_refused.set(true);
                }
                result
            });
            if checkpoint_refused.get() {
                return crate::derived::refused_inspection(outcome);
            }
            match outcome {
                Ok(ControlFlow::Continue(_)) => {}
                Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
                Err(JournalError::Derived(derived)) if route.owns_damage(&derived) => {
                    retain_first_fault(route, &mut damaged, JournalError::Derived(derived))?;
                }
                Err(other) => return Err(other),
            }
        }
    }
    drop(fence_index);
    let mut fenced = IsolationBuffer::new(memory);
    fenced.reserve(damaged.entries.len())?;
    for tables in &families {
        for route in &routed.entries {
            if route.generation != tables.generation() {
                continue;
            }
            let Some(index) = route.damage else {
                continue;
            };
            let checked = checkpoint();
            if crate::derived::projection_entry()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            checked?;
            let cause = damaged
                .entries
                .get_mut(index.get() - 1)
                .and_then(Option::take)
                .ok_or(DerivedError::UnreportedSourceInspection)?;
            fenced.push(NamespaceFencing {
                namespace: route.namespace,
                generation: route.generation,
                cause: super::IsolationCause::prepare(memory, cause)?,
            })?;
        }
    }
    drop(damaged);
    drop(routed);
    fenced.into_owned().map(ControlFlow::Continue)
}

fn retain_first_fault<A>(
    route: &mut RoutedNamespace,
    damaged: &mut IsolationBuffer<'_, '_, A, Option<JournalError>>,
    cause: JournalError,
) -> Result<(), JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    damaged.push(Some(cause))?;
    route.damage = NonZeroUsize::new(damaged.entries.len());
    Ok(())
}

/// Every routed namespace with its verified header, in namespace digest order.
fn routed_namespaces<'workspace, 'resources, A>(
    reader: &impl StoreRead,
    families: &ActiveFamilies,
    skip: &[FamilyGeneration],
    memory: &'workspace ScopedMemory<'resources, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
) -> Result<
    ControlFlow<(), IsolationBuffer<'workspace, 'resources, A, RoutedNamespace>>,
    JournalError,
>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let mut routed = IsolationBuffer::new(memory);
    let walked = visit_routes(reader, memory, checkpoint, |namespace, generation| {
        if skip.contains(&generation) {
            return Ok(ControlFlow::Continue(()));
        }
        require_route_header(reader, families, namespace, generation)?;
        routed.push_checked(RoutedNamespace {
            generation,
            namespace,
            damage: None,
        })
    })?;
    if matches!(walked, ControlFlow::Continue(ControlFlow::Continue(()))) {
        Ok(ControlFlow::Continue(routed))
    } else {
        Ok(ControlFlow::Break(()))
    }
}

/// Streams the owner and element index rows of one family.
///
/// Records every namespace that has a row its claims do not account for.
/// A row the pass memory cannot check is no damage.
/// Returns `false` when a row names a namespace that is neither routed to the family nor fenced in it.
fn check_index_rows<A>(
    reader: &impl StoreRead,
    tables: &FamilyTables,
    routed: &mut [RoutedNamespace],
    fences: &Fences<impl AsRef<[FenceRecord]>>,
    damaged: &mut IsolationBuffer<'_, '_, A, Option<JournalError>>,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), bool>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let mut owned = true;
    let mut warned = false;
    let generation = tables.generation();
    let known_routes = RefCell::new(routed);
    let mut sources = IndexSourceVerification::new(reader, tables, memory);
    for (partition, table, namespace_of_row) in [
        (
            IndexPartition::Owner,
            tables.owners()?,
            owner_namespace as fn(&[u8]) -> Option<&[u8]>,
        ),
        (
            IndexPartition::Element,
            tables.elements()?,
            element_namespace as fn(&[u8]) -> Option<&[u8]>,
        ),
    ] {
        let outcome = visit_raw_shapes::<_, (), _>(
            reader,
            table,
            memory,
            checkpoint,
            |key, length| {
                let namespace = namespace_of_row(key)
                    .ok_or(DerivedError::NonCanonical)
                    .and_then(namespace_of_key)?;
                if fences.contains(generation, namespace) {
                    return Ok(PreparedRow::SkipRow);
                }
                let known = known_routes.borrow();
                let saved = known
                    .binary_search_by_key(&namespace, |route| route.namespace)
                    .ok()
                    .and_then(|index| known.get(index).map(|route| (index, route)))
                    .filter(|(_, route)| route.generation == generation);
                let Some((index, route)) = saved else {
                    owned = false;
                    return Ok(PreparedRow::SkipRow);
                };
                if route.damage.is_some() {
                    return Ok(PreparedRow::SkipRow);
                }
                Ok(PreparedRow::Deliver((index, length)))
            },
            |key, (index, length)| {
                let mut known = known_routes.borrow_mut();
                let route = known
                    .get_mut(index)
                    .ok_or(DerivedError::UnreportedSourceInspection)?;
                let checkpoint_refused = std::cell::Cell::new(false);
                let checkpoint_frame = memory.reserve(size_of_val(&checkpoint_refused) as u64);
                if crate::derived::projection_entry()?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                let _checkpoint_frame = checkpoint_frame.map_err(Into::<DerivedError>::into)?;
                let outcome = partition.verify_row(&mut sources, key, length, &|| {
                    let result = checkpoint();
                    if result.is_err() {
                        checkpoint_refused.set(true);
                    }
                    result
                });
                if checkpoint_refused.get() {
                    return crate::derived::refused_inspection(outcome);
                }
                match outcome {
                    Ok(ControlFlow::Continue(())) => {}
                    Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
                    Err(JournalError::Derived(refusal)) if route.owns_damage(&refusal) => {
                        retain_first_fault(route, damaged, JournalError::Derived(refusal))?;
                    }
                    Err(JournalError::Derived(refusal))
                        if NamespaceUnverified::holds(&route.namespace, &refusal) =>
                    {
                        // The count mismatch can outlive the source outcome. Name its first unchecked row.
                        if !warned {
                            warned = true;
                            tracing::warn!(
                                namespace = ?route.namespace,
                                ?generation,
                                ?refusal,
                                "pass memory prevented index verification, raise the limit and reopen the project"
                            );
                        }
                    }
                    Err(other) => return Err(other),
                }
                Ok(ControlFlow::Continue(()))
            },
        )?;
        if !matches!(outcome, ControlFlow::Continue(ControlFlow::Continue(()))) {
            return Ok(ControlFlow::Break(()));
        }
    }
    Ok(ControlFlow::Continue(owned))
}

#[cfg(test)]
mod tests;
