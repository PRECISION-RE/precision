//! The physical enumerator: the totals the rows of the families, the routes and the control records give, counted from
//! the rows themselves and never from a decoded catalogue root.

use precision_resource_bounds::{ResourceAdmission, ScopedMemory};
use precision_store::{StoreRead, TableName};
use std::ops::ControlFlow;

use super::super::accounting::{add, row_shape_bytes};
use super::super::storage::{
    FamilyDirectory, Fences, ReservedCatalogRoot, ScopedFamilyDirectory, baseline_loss_bytes_until,
    selected_generation, traversal,
};
use super::controls::{attestation_bytes, layout_bytes};
use super::envelope::{Envelope, root_variable_bytes};
use super::header_lifecycle::{HeaderLifecycle, visit_header_lifecycles};
use super::measures::Measures;
use crate::constants::STATE_TABLE;
#[cfg(test)]
use crate::derived::FamilyTables;
use crate::derived::{DERIVED_CATALOG_KEY, ScopedFamilyTables};
use crate::schema::{FamilyDescriptor, FamilyGeneration, NamespaceRoute};
use crate::{DerivedError, JournalError};

/// The totals a successor root records.
pub(crate) struct Totals {
    pub(crate) namespace_count: u64,
    pub(crate) cumulative_bytes: u64,
}

/// Counts routes and retained bytes while reconciling sealed rows with their published receipts.
pub(crate) fn recounted_totals(
    writer: &impl StoreRead,
    directory: &FamilyDirectory<impl AsRef<[FamilyDescriptor]>>,
    sealing: &[(FamilyGeneration, u64)],
    memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
    checkpoint: &mut impl FnMut() -> Result<ControlFlow<()>, JournalError>,
) -> Result<ControlFlow<(), Totals>, JournalError> {
    const ROUTE_PREFIX: &[u8; NamespaceRoute::PREFIX.len()] =
        NamespaceRoute::PREFIX.first_chunk().unwrap();

    let sealed_bytes = directory.sealed_bytes()?;
    let ControlFlow::Continue(losses) = baseline_loss_bytes_until(writer, checkpoint)? else {
        return Ok(ControlFlow::Break(()));
    };
    let ControlFlow::Continue(fences) = Fences::count_bytes_until(writer, checkpoint)? else {
        return Ok(ControlFlow::Break(()));
    };
    let mut cumulative_bytes = add(add(sealed_bytes, losses)?, fences)?;
    for (generation, expected) in directory.sealed() {
        let ControlFlow::Continue(actual) =
            family_row_bytes(writer, generation, memory, checkpoint)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if actual != expected {
            return Err(DerivedError::CumulativeBytesMismatch { expected, actual }.into());
        }
    }
    for (_, bytes) in sealing {
        cumulative_bytes = add(cumulative_bytes, *bytes)?;
    }
    for generation in directory.active_generations() {
        if sealing.iter().all(|(sealing, _)| *sealing != generation) {
            let ControlFlow::Continue(bytes) =
                family_row_bytes(writer, generation, memory, checkpoint)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            cumulative_bytes = add(cumulative_bytes, bytes)?;
        }
    }
    let mut namespace_count: u64 = 0;
    let routes =
        traversal::visit_borrowed_prefix(writer, STATE_TABLE, ROUTE_PREFIX, |key, value| {
            if checkpoint()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            namespace_count = add(namespace_count, 1)?;
            cumulative_bytes = add(cumulative_bytes, row_shape_bytes(key, value.len()))?;
            Ok(ControlFlow::Continue(()))
        })?;
    Ok(routes.map_continue(|()| Totals {
        namespace_count,
        cumulative_bytes,
    }))
}

/// The bytes the headers, items and index rows of one family hold in the catalogue accounting.
pub(crate) fn family_row_bytes(
    reader: &impl StoreRead,
    generation: FamilyGeneration,
    memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
    checkpoint: &mut impl FnMut() -> Result<ControlFlow<()>, JournalError>,
) -> Result<ControlFlow<(), u64>, JournalError> {
    let ControlFlow::Continue(names) =
        ScopedFamilyTables::read_until(generation, memory, checkpoint)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let tables = names.tables();
    let mut total: u64 = 0;
    for table in [
        tables.namespaces()?,
        tables.items()?,
        tables.owners()?,
        tables.elements()?,
    ] {
        let ControlFlow::Continue(bytes) = table_bytes(reader, table, &[], checkpoint)? else {
            return Ok(ControlFlow::Break(()));
        };
        total = add(total, bytes)?;
    }
    Ok(ControlFlow::Continue(total))
}

/// Counts raw key/value bytes under the original checkpoint without staging a page of keys.
pub(super) fn table_bytes<const N: usize>(
    reader: &impl StoreRead,
    table: TableName<'_>,
    prefix: &[u8; N],
    checkpoint: &mut impl FnMut() -> Result<ControlFlow<()>, JournalError>,
) -> Result<ControlFlow<(), u64>, JournalError> {
    let mut total = 0;
    let walked = traversal::visit_borrowed_prefix(reader, table, prefix, |key, value| {
        if checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        total = add(total, row_shape_bytes(key, value.len()))?;
        Ok(ControlFlow::Continue(()))
    })?;
    Ok(walked.map_continue(|()| total))
}

/// Bytes of the selected root row, zero when the family stores none.
fn root_row_bytes(
    reader: &impl StoreRead,
    selected: FamilyGeneration,
    memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
    checkpoint: &mut impl FnMut() -> Result<ControlFlow<()>, JournalError>,
) -> Result<ControlFlow<(), u64>, JournalError> {
    let ControlFlow::Continue(names) =
        ScopedFamilyTables::read_until(selected, memory, checkpoint)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let mut bytes = 0;
    reader.visit(
        names.tables().catalog()?,
        DERIVED_CATALOG_KEY,
        &mut |key, value| {
            bytes = row_shape_bytes(key, value.len());
            ControlFlow::Break(())
        },
    )?;
    Ok(ControlFlow::Continue(bytes))
}

/// Variable bytes of a root that decodes, zero for an absent or damaged one.
fn decoded_root_variable_bytes<A>(
    root: Result<ControlFlow<(), ReservedCatalogRoot<'_, '_, A>>, JournalError>,
) -> Result<ControlFlow<(), u64>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    match root {
        Ok(ControlFlow::Continue(root)) => {
            Ok(ControlFlow::Continue(root_variable_bytes(root.root())?))
        }
        Ok(ControlFlow::Break(())) => Ok(ControlFlow::Break(())),
        Err(JournalError::Derived(DerivedError::MissingCatalog)) => Ok(ControlFlow::Continue(0)),
        Err(JournalError::Derived(refusal)) if !refusal.prevents_damage_attribution() => {
            Ok(ControlFlow::Continue(0))
        }
        Err(other) => Err(other),
    }
}

/// The figures of the stored catalogue counted from its rows, for the admission of a transition that may repair a
/// store whose root or headers do not decode.
///
/// `N` is the header rows of every family, `B` is the recount of the rows, the attestations, the layout rows and the
/// stored length of the selected root row, and `M` and `E` come from the routed headers that decode: a header that does
/// not decode keeps its whole row in `O`, as damage the transition may be about to fence. The root is read for its
/// variable bytes when it decodes and counts none when it does not.
///
/// # Errors
///
/// Every enumeration, backend, resource and overflow failure, typed: a figure that cannot be established is an honest
/// inability to establish the transition, never zero usage.
pub(crate) fn physical_measures(
    reader: &impl StoreRead,
    memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    invalid_root: Option<crate::FamilyGeneration>,
    isolating: &[(precision_claims::NamespaceId, FamilyGeneration)],
) -> Result<ControlFlow<(), Measures>, JournalError> {
    if crate::derived::checked_checkpoint(&mut || checkpoint())?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let mut census_checkpoint = || crate::derived::checked_checkpoint(&mut || checkpoint());
    let ControlFlow::Continue(directory) =
        ScopedFamilyDirectory::read(reader, memory, &mut census_checkpoint)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let view = directory.view();
    let ControlFlow::Continue(totals) =
        recounted_totals(reader, &view, &[], memory, &mut census_checkpoint)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let header_rows = {
        let ControlFlow::Continue(counted) =
            super::super::storage::ReservedProductionCount::read_with_fences(
                reader,
                &view,
                isolating,
                memory,
                &mut || checkpoint(),
            )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        counted.count()
    };
    if census_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let selected = selected_generation(reader)?;
    let ControlFlow::Continue(root_row) =
        root_row_bytes(reader, selected, memory, &mut census_checkpoint)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let ControlFlow::Continue(attestations) =
        attestation_bytes(reader, &view, memory, &mut census_checkpoint)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let ControlFlow::Continue(layout) =
        layout_bytes(reader, &view, memory, &mut census_checkpoint)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let bytes = add(
        add(add(totals.cumulative_bytes, attestations)?, layout)?,
        root_row,
    )?;
    let envelope = Envelope::new()?;
    let checkpoint_refused = std::cell::Cell::new(false);
    let checkpoint_frame = memory.reserve(size_of_val(&checkpoint_refused) as u64);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let checkpoint_frame = checkpoint_frame.map_err(Into::<DerivedError>::into)?;
    let checked = || {
        let result = checkpoint();
        if result.is_err() {
            checkpoint_refused.set(true);
        }
        result
    };
    let ControlFlow::Continue((lifecycle, reserve)) = measure_lifecycle(
        reader,
        &view,
        memory,
        &checked,
        &checkpoint_refused,
        &envelope,
        totals.namespace_count,
    )?
    else {
        return Ok(ControlFlow::Break(()));
    };
    drop(directory);
    let root_variable = if invalid_root == Some(selected) {
        0
    } else {
        let root = ReservedCatalogRoot::read_stored_checked(reader, memory, &checked);
        if checkpoint_refused.get() {
            return root.map(|_| ControlFlow::Break(()));
        }
        let ControlFlow::Continue(variable) = decoded_root_variable_bytes(root)? else {
            return Ok(ControlFlow::Break(()));
        };
        variable
    };
    drop(checkpoint_frame);
    Ok(ControlFlow::Continue(Measures {
        namespaces: header_rows,
        bytes,
        lifecycle: add(lifecycle, root_variable)?,
        reserve: add(reserve, envelope.root())?,
    }))
}

fn measure_lifecycle(
    reader: &impl StoreRead,
    view: &FamilyDirectory<impl AsRef<[FamilyDescriptor]>>,
    memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
    checked: &dyn Fn() -> Result<(), JournalError>,
    checkpoint_refused: &std::cell::Cell<bool>,
    envelope: &Envelope,
    namespace_count: u64,
) -> Result<ControlFlow<(), (u64, u64)>, JournalError> {
    let (mut lifecycle, mut reserve) = (0_u64, 0_u64);
    let walked = visit_header_lifecycles(
        reader,
        view,
        memory,
        checked,
        |namespace, tables, projected| {
            // A header the pass memory cannot validate, or that is damaged, counts its whole row in the output and no slot.
            let projected = match projected {
                Err(refusal) if checkpoint_refused.get() => return Err(refusal.into()),
                Err(damage)
                    if damage.establishes_namespace_damage(&namespace, tables.generation()) =>
                {
                    return Ok(ControlFlow::Continue(()));
                }
                other => other,
            };
            if let Some(header) = HeaderLifecycle::verified(namespace, projected)? {
                let figure = envelope.figure_from_slots(
                    header.slot,
                    header.unavailable_producer,
                    namespace_count,
                )?;
                lifecycle = add(lifecycle, figure.slot)?;
                reserve = add(reserve, figure.effective())?;
            }
            Ok(ControlFlow::Continue(()))
        },
    );
    match walked {
        Ok(ControlFlow::Continue(_)) => {}
        Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
        // A routed walk the damage of the family stops leaves no lifecycle figure: every byte stays in `O`, which only
        // makes the output larger, and the resource and store failures stay typed.
        Err(JournalError::Derived(damage))
            if !checkpoint_refused.get() && !damage.prevents_damage_attribution() =>
        {
            (lifecycle, reserve) = (0, 0);
        }
        Err(other) => return Err(other),
    }
    Ok(ControlFlow::Continue((lifecycle, reserve)))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use precision_project_format::{
        Expectation, GrammarError, SourceError, SourceKind, StoredRootError,
    };
    use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
    use precision_store::{Store, StoreWriter};

    use super::*;

    #[test]
    fn a_sealed_receipt_must_match_the_retained_raw_rows() {
        use crate::schema::FamilyDescriptor;
        use std::num::NonZeroU64;

        let (_directory, store, _, _) = crate::derived::test_pending_header_catalogue(0);
        let generation = FamilyGeneration::new(NonZeroU64::new(2).unwrap());
        let tables = FamilyTables::of(generation);
        let mut writer = store.write().unwrap();
        writer
            .put(
                STATE_TABLE,
                &FamilyDescriptor::key(generation),
                &FamilyDescriptor::active(generation).sealed(0).encode(),
            )
            .unwrap();
        let key = b"opaque";
        let value = b"retained";
        writer.put(tables.items().unwrap(), key, value).unwrap();
        writer.commit().unwrap();

        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let reader = store.read().unwrap();
        let result = physical_measures(&reader, &memory, &|| Ok(()), None, &[]);
        assert!(
            matches!(result, Err(JournalError::Derived(DerivedError::CumulativeBytesMismatch {
            expected: 0, actual,
        })) if actual == (key.len() + value.len()) as u64)
        );
        assert_eq!(
            reader.get(tables.items().unwrap(), key).unwrap().as_deref(),
            Some(value.as_slice())
        );
    }

    #[test]
    fn physical_measurement_keeps_header_and_root_checkpoint_refusals() {
        let (_directory, store, _, _) = crate::derived::test_pending_header_catalogue(0);
        let reader = store.read().unwrap();
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let (root_entry, inside_header) = physical_stop_positions(&reader, &memory);
        let measure_with_refusal = |stop_at, failure: fn() -> JournalError| {
            let calls = Cell::new(0);
            let result = physical_measures(
                &reader,
                &memory,
                &|| {
                    calls.set(calls.get() + 1);
                    if calls.get() == stop_at {
                        return Err(failure());
                    }
                    Ok(())
                },
                None,
                &[],
            );
            assert_eq!(calls.get(), stop_at);
            assert_eq!(memory.retained_bytes(), 32);
            result
        };
        let refusal = measure_with_refusal(inside_header, || {
            DerivedError::StoredSource(StoredRootError::Source {
                source: SourceError::Grammar(GrammarError {
                    offset: 91,
                    expected: Expectation::Value,
                    found: SourceKind::End,
                }),
            })
            .into()
        });
        assert!(matches!(
            refusal,
            Err(JournalError::Derived(DerivedError::StoredSource(
                StoredRootError::Source {
                    source: SourceError::Grammar(GrammarError {
                        offset: 91,
                        expected: Expectation::Value,
                        found: SourceKind::End,
                    })
                }
            )))
        ));
        let refusal = measure_with_refusal(inside_header, || {
            DerivedError::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit: 41,
                attempted: 42,
            })
            .into()
        });
        assert!(matches!(
            refusal,
            Err(JournalError::Derived(DerivedError::Bound(
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory,
                    limit: 41,
                    attempted: 42,
                }
            )))
        ));
        let refusal = measure_with_refusal(root_entry, || DerivedError::MissingCatalog.into());
        assert!(matches!(
            refusal,
            Err(JournalError::Derived(DerivedError::MissingCatalog))
        ));
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    fn physical_stop_positions(
        reader: &impl StoreRead,
        memory: &ScopedMemory<'_, ResourceBounds>,
    ) -> (usize, usize) {
        let visit_count = Cell::new(0);
        let checkpoint = || {
            visit_count.set(visit_count.get() + 1);
            Ok(())
        };
        assert!(
            physical_measures(reader, memory, &checkpoint, None, &[])
                .unwrap()
                .is_continue()
        );
        let complete_visits = visit_count.replace(0);
        let root = ReservedCatalogRoot::read_stored_checked(reader, memory, &checkpoint)
            .unwrap()
            .continue_value()
            .expect("stored root completes");
        drop(root);
        let root_visits = visit_count.replace(0);
        let directory = FamilyDirectory::read(reader).unwrap();
        let name_visits = Cell::new(0);
        assert!(
            crate::derived::storage::ActiveFamilies::with_directory_in(
                reader,
                &directory,
                memory,
                &|| {
                    name_visits.set(name_visits.get() + 1);
                    Ok(())
                },
                |_| Ok(ControlFlow::Continue(())),
            )
            .unwrap()
            .is_continue()
        );
        let fence_visits = Cell::new(0);
        assert!(
            crate::derived::storage::ScopedFences::read(reader, memory, &|| {
                fence_visits.set(fence_visits.get() + 1);
                Ok(())
            })
            .unwrap()
            .is_continue()
        );
        let header_visits = Cell::new(0);
        let routed = visit_header_lifecycles(
            reader,
            &directory,
            memory,
            &|| {
                header_visits.set(header_visits.get() + 1);
                Ok(())
            },
            |_, _, projected| {
                projected?;
                Ok(ControlFlow::Continue(()))
            },
        )
        .unwrap();
        assert_eq!(routed, ControlFlow::Continue(1));
        // Count backward from the known final root and routed-header phases.
        let root_entry = complete_visits - root_visits + 1;
        // The routed cursor checks once before the first header consumer.
        let inside_header =
            root_entry - header_visits.get() + name_visits.get() + fence_visits.get() + 2;
        (root_entry, inside_header)
    }
}
