//! Header admission and complete resource outcomes shared by catalogue and revision reads.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::ControlFlow;

use precision_claims::{NamespaceId, ReadCertificate, SelectedAnalysisSet};
use precision_resource_bounds::{
    MemoryReservation, ResourceAdmission, ResourceBounds, ScopedMemory,
};
use precision_store::StoreRead;

#[cfg(test)]
use super::CatalogRoot;
use super::catalog_identity::{CensusBudget, CensusCharges};
#[cfg(test)]
use super::catalog_root::ReservedCatalogRoot;
use super::editions::{NamespaceAssessment, ScopedOutcome};
use super::generation::visit_routed_namespaces_until;
use super::{ActiveFamilies, NamespaceUnverified, ScopedFences};
use crate::JournalError;
use crate::derived::{
    CatalogNamespace, DerivedCatalog, DerivedError, FamilyTables, Part, PlanParts,
};

/// Reads requested metadata after the common canonical selection/outcome census.
///
/// # Errors
/// Root, route, header and selected-part failures retain their typed causes.
pub(crate) fn read_catalog_view(
    reader: &impl StoreRead,
    plan: &PlanParts<'_>,
    selected: &SelectedAnalysisSet,
    bounds: &ResourceBounds,
) -> Result<ControlFlow<(), super::CatalogRead>, JournalError> {
    let memory = ScopedMemory::new(bounds);
    read_catalog_view_in(reader, plan, selected, bounds, &memory, &|| Ok(()))
}

/// An observed item partition already checked by this catalogue's completed census.
pub(super) struct CensusedObservedItems<
    'view,
    'memory,
    'resources,
    R: StoreRead,
    A: ResourceAdmission + ?Sized,
> {
    reader: &'view R,
    tables: &'view FamilyTables,
    namespace: NamespaceId,
    memory: &'memory ScopedMemory<'resources, A>,
}

impl<'view, 'memory, 'resources, R: StoreRead, A: ResourceAdmission + ?Sized>
    CensusedObservedItems<'view, 'memory, 'resources, R, A>
{
    pub(super) fn into_parts(
        self,
    ) -> (
        &'view R,
        &'view FamilyTables,
        NamespaceId,
        &'memory ScopedMemory<'resources, A>,
    ) {
        (self.reader, self.tables, self.namespace, self.memory)
    }
}

/// Reads requested metadata under the caller's original memory and checkpoint.
pub(crate) fn read_catalog_view_in<A>(
    reader: &impl StoreRead,
    plan: &PlanParts<'_>,
    selected: &SelectedAnalysisSet,
    bounds: &ResourceBounds,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), super::CatalogRead>, JournalError>
where
    A: precision_resource_bounds::ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    if memory.admission().shares_live_and_source_admission() {
        read_with_budget(
            reader,
            plan,
            selected,
            memory,
            checkpoint,
            &CensusBudget::new(bounds, memory),
        )
    } else {
        read_with_budget(
            reader,
            plan,
            selected,
            memory,
            checkpoint,
            &CensusBudget::independent(bounds, memory),
        )
    }
}

fn read_with_budget<A>(
    reader: &impl StoreRead,
    plan: &PlanParts<'_>,
    selected: &SelectedAnalysisSet,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    budget: &CensusBudget<'_, '_, A, impl CensusCharges<A>>,
) -> Result<ControlFlow<(), super::CatalogRead>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let mut namespaces = BTreeMap::new();
    let mut unverified = BTreeSet::new();
    let census = ScopedMemory::new(budget);
    let ControlFlow::Continue(projection) = super::catalog_identity::catalog_projection(
        reader,
        selected,
        &census,
        checkpoint,
        Some(&mut |outcome| {
            unverified.insert(outcome);
            Ok(ControlFlow::Continue(()))
        }),
    )?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let visited = projection.visit(checkpoint, |namespace, tables| {
        let parts = {
            let ControlFlow::Continue(source) = super::editions::resolve::read_production_facts(
                reader,
                tables,
                namespace,
                crate::NamespaceSource::Observed,
                memory,
            )?
            else {
                return Ok(ControlFlow::Break(()));
            };
            let source = source.ok_or(DerivedError::MissingNamespace { namespace })?;
            let _planning = memory
                .reserve(size_of::<crate::derived::NamespacePlanningFacts>() as u64)
                .map_err(Into::<DerivedError>::into)?;
            plan(namespace, &source.planning_facts())
        };
        let ControlFlow::Continue(header) =
            super::editions::read_namespace_metadata(reader, tables, namespace, memory)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        // The completed census checked this route and its observed items on the same view.
        let censused = reader.has_stable_read_view()
            && !unverified
                .iter()
                .any(|outcome| outcome.namespace == namespace);
        let items = CensusedObservedItems {
            reader,
            tables,
            namespace,
            memory,
        };
        let ControlFlow::Continue(held) = load_parts(&items, censused, header, parts, checkpoint)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        namespaces.insert(namespace, held);
        Ok(ControlFlow::Continue(()))
    })?;
    if visited.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(super::CatalogRead {
        catalog: DerivedCatalog::builder()
            .incarnation(projection.root.incarnation())
            .revision(projection.root.revision())
            .namespaces(namespaces)
            .unverified(unverified)
            .build(),
        view: projection.view,
    }))
}

/// Loads the requested parts of one namespace and leaves the others in the store.
///
/// `censused` states that a completed census checked the observed items on the same view.
fn load_parts<A>(
    items: &CensusedObservedItems<'_, '_, '_, impl StoreRead, A>,
    censused: bool,
    header: super::NamespaceHeader,
    parts: crate::derived::part_plan::PartPlan,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), CatalogNamespace>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let &CensusedObservedItems {
        reader,
        tables,
        namespace,
        memory,
    } = items;
    let rows = if parts.claims || parts.reads || parts.qualification {
        let observed = if censused {
            super::editions::ObservedRows::read_from_census(
                CensusedObservedItems {
                    reader,
                    tables,
                    namespace,
                    memory,
                },
                &mut || checkpoint(),
            )
        } else {
            super::editions::ObservedRows::read(reader, tables, namespace, memory, &mut || {
                checkpoint()
            })
        };
        let ControlFlow::Continue(rows) = observed? else {
            return Ok(ControlFlow::Break(()));
        };
        Some(rows)
    } else {
        None
    };
    let claims = rows
        .as_ref()
        .filter(|_| parts.claims)
        .map(|rows| rows.claims(reader))
        .transpose()?
        .map_or(Part::Stored, Part::Loaded);
    let reads = rows
        .as_ref()
        .filter(|_| parts.reads)
        .map(|rows| {
            rows.ordinals(reader, super::RowKind::Read)
                .map(ReadCertificate::new)
        })
        .transpose()?
        .map_or(Part::Stored, Part::Loaded);
    let qualification = rows
        .as_ref()
        .filter(|_| parts.qualification)
        .map(|rows| rows.qualification(reader, &header))
        .transpose()?
        .map_or(Part::Stored, Part::Loaded);
    #[cfg(feature = "test-support")]
    crate::item_materialization_probe::record_parts(
        namespace,
        matches!(&claims, Part::Loaded(_)),
        matches!(&reads, Part::Loaded(_)),
        matches!(&qualification, Part::Loaded(_)),
    );
    Ok(ControlFlow::Continue(CatalogNamespace {
        header,
        claims,
        reads,
        qualification,
    }))
}

/// Current root and complete canonical verification outcomes, retaining no namespace metadata.
///
/// # Errors
/// Root, route and header failures retain their typed causes.
#[cfg(test)]
fn read_catalog_outcomes(
    reader: &impl StoreRead,
    bounds: &ResourceBounds,
) -> Result<(CatalogRoot, BTreeSet<NamespaceUnverified>), JournalError> {
    let mut outcomes = BTreeSet::new();
    let root = visit_admitted_namespaces(
        reader,
        bounds,
        |outcome| {
            outcomes.insert(outcome);
            Ok(())
        },
        |_, _| Ok(()),
    )?;
    Ok((root, outcomes))
}

/// Visits admitted namespaces and emits every verification outcome in canonical tuple order.
#[cfg(test)]
fn visit_admitted_namespaces(
    reader: &impl StoreRead,
    bounds: &ResourceBounds,
    mut outcome: impl FnMut(NamespaceUnverified) -> Result<(), JournalError>,
    mut visit: impl FnMut(NamespaceId, &FamilyTables) -> Result<(), JournalError>,
) -> Result<CatalogRoot, JournalError> {
    let memory = ScopedMemory::new(bounds);
    let ControlFlow::Continue(completed) = visit_admitted_namespaces_in(
        reader,
        &memory,
        |entry| outcome(entry).map(ControlFlow::<std::convert::Infallible>::Continue),
        |namespace, tables| visit(namespace, tables).map(ControlFlow::Continue),
    )?
    else {
        panic!("the test census stopped during root projection");
    };
    Ok(super::traversal::complete(completed).into_inner())
}

/// Visits the census with shared header/item source workspace and typed consumer stops.
///
/// Only completion certifies the root's namespace count and reverse ownership.
///
/// # Errors
/// Original source, admission, route, callback or backend refusal.
#[cfg(test)]
fn visit_admitted_namespaces_in<'memory, 'resources, Stopped>(
    reader: &impl StoreRead,
    memory: &'memory ScopedMemory<'resources, ResourceBounds>,
    outcome: impl FnMut(NamespaceUnverified) -> Result<ControlFlow<Stopped>, JournalError>,
    mut visit: impl FnMut(NamespaceId, &FamilyTables) -> Result<ControlFlow<Stopped>, JournalError>,
) -> Result<
    ControlFlow<(), ControlFlow<Stopped, ReservedCatalogRoot<'memory, 'resources, ResourceBounds>>>,
    JournalError,
> {
    let ControlFlow::Continue(root) = ReservedCatalogRoot::read_stored(reader, memory)? else {
        return Ok(ControlFlow::Break(()));
    };
    let mut residency = memory.empty_reservation();
    match visit_admitted_namespace_rows_with_checkpoint(
        reader,
        CensusExtent {
            namespaces: root.root().namespace_count,
            started: false,
        },
        memory,
        &mut residency,
        &|| Ok(()),
        outcome,
        |namespace, tables, verified| {
            if verified {
                visit(namespace, tables)
            } else {
                Ok(ControlFlow::Continue(()))
            }
        },
    )? {
        ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
        ControlFlow::Continue(ControlFlow::Break(stopped)) => {
            Ok(ControlFlow::Continue(ControlFlow::Break(stopped)))
        }
        ControlFlow::Continue(ControlFlow::Continue(())) => {
            Ok(ControlFlow::Continue(ControlFlow::Continue(root)))
        }
    }
}

/// Namespaces a census must meet, and whether its caller already consulted the checkpoint.
#[derive(Clone, Copy)]
pub(crate) struct CensusExtent {
    pub(crate) namespaces: u64,
    pub(crate) started: bool,
}

/// Keeps one caller checkpoint across namespace assessment, row validation and consumer delivery.
pub(crate) fn visit_admitted_namespace_rows_with_checkpoint<'memory, 'resources, Stopped, A>(
    reader: &impl StoreRead,
    extent: CensusExtent,
    memory: &'memory ScopedMemory<'resources, A>,
    residency: &mut MemoryReservation<'memory, 'resources, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    mut outcome: impl FnMut(NamespaceUnverified) -> Result<ControlFlow<Stopped>, JournalError>,
    visit: impl FnMut(NamespaceId, &FamilyTables, bool) -> Result<ControlFlow<Stopped>, JournalError>,
) -> Result<ControlFlow<(), ControlFlow<Stopped>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    visit_namespace_assessments(
        reader,
        extent,
        memory,
        residency,
        checkpoint,
        |assessment| assessment.visit(&mut outcome),
        visit,
    )
}

/// Consumes the same assessed scopes without expanding the live assessment.
pub(super) fn drain_admitted_namespace_scopes<'memory, 'resources, A>(
    reader: &impl StoreRead,
    extent: CensusExtent,
    memory: &'memory ScopedMemory<'resources, A>,
    residency: &mut MemoryReservation<'memory, 'resources, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    mut scopes: impl FnMut(&NamespaceId, &[ScopedOutcome]) -> Result<ControlFlow<()>, JournalError>,
    visit: impl FnMut(NamespaceId, &FamilyTables, bool) -> Result<ControlFlow<()>, JournalError>,
) -> Result<ControlFlow<(), ControlFlow<()>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    visit_namespace_assessments(
        reader,
        extent,
        memory,
        residency,
        checkpoint,
        |assessment| {
            assessment
                .drain_scopes(&mut scopes)
                .map(ControlFlow::Continue)
        },
        visit,
    )
}

fn visit_namespace_assessments<'memory, 'resources, Stopped, A>(
    reader: &impl StoreRead,
    extent: CensusExtent,
    memory: &'memory ScopedMemory<'resources, A>,
    residency: &mut MemoryReservation<'memory, 'resources, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    mut deliver: impl FnMut(
        &mut NamespaceAssessment<'_, '_, 'memory, 'resources, A>,
    ) -> Result<ControlFlow<(), ControlFlow<Stopped>>, JournalError>,
    mut visit: impl FnMut(
        NamespaceId,
        &FamilyTables,
        bool,
    ) -> Result<ControlFlow<Stopped>, JournalError>,
) -> Result<ControlFlow<(), ControlFlow<Stopped>>, JournalError>
where
    A: precision_resource_bounds::ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if !extent.started {
        checkpoint()?;
    }
    let families = ActiveFamilies::read(reader)?;
    let ControlFlow::Continue(traversed) =
        ScopedFences::with_read_in(reader, memory, checkpoint, |fences| {
            visit_routed_namespaces_until(
                reader,
                &families,
                fences,
                memory,
                checkpoint,
                |namespace, tables| {
                    checkpoint()?;
                    let ControlFlow::Continue(mut assessment) =
                        super::editions::NamespaceRead::builder()
                            .namespace(&namespace)
                            .tables(tables)
                            .memory(memory)
                            .build()
                            .assess_in(reader, checkpoint, residency)?
                    else {
                        return Ok(ControlFlow::Break(ControlFlow::Break(())));
                    };
                    let verified = assessment.metadata_verified();
                    match deliver(&mut assessment)? {
                        ControlFlow::Break(()) => {
                            return Ok(ControlFlow::Break(ControlFlow::Break(())));
                        }
                        ControlFlow::Continue(ControlFlow::Break(stopped)) => {
                            return Ok(ControlFlow::Break(ControlFlow::Continue(stopped)));
                        }
                        ControlFlow::Continue(ControlFlow::Continue(())) => {}
                    }
                    drop(assessment);
                    checkpoint()?;
                    Ok(match visit(namespace, tables, verified)? {
                        ControlFlow::Break(stopped) => {
                            ControlFlow::Break(ControlFlow::Continue(stopped))
                        }
                        ControlFlow::Continue(()) => ControlFlow::Continue(()),
                    })
                },
            )
        })?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let actual = match traversed {
        ControlFlow::Break(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
        ControlFlow::Break(ControlFlow::Continue(stopped)) => {
            return Ok(ControlFlow::Continue(ControlFlow::Break(stopped)));
        }
        ControlFlow::Continue(actual) => actual,
    };
    if actual != extent.namespaces {
        return Err(DerivedError::NamespaceCountMismatch {
            expected: extent.namespaces,
            actual,
        }
        .into());
    }
    checkpoint()?;
    Ok(ControlFlow::Continue(ControlFlow::Continue(())))
}

#[cfg(test)]
mod observed_census_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use precision_resource_bounds::ResourceBound;
    use precision_store::Store;

    #[test]
    fn the_root_stays_admitted_during_census_callbacks_and_through_a_complete_result() {
        let (_directory, store, expected, _) =
            crate::derived::tests::support::pending_header_catalogue(0);
        assert_root_residency(&store.read().unwrap(), &expected);
        assert_root_residency(&store.write().unwrap(), &expected);
    }

    fn assert_root_residency(reader: &impl StoreRead, expected: &CatalogRoot) {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let root_retained = 32 + size_of::<ReservedCatalogRoot<'_, '_, ResourceBounds>>() as u64;
        let routed_retained = root_retained + super::super::generation::ROUTE_CURSOR_BYTES;
        let mut visited = 0;
        let ControlFlow::Continue(complete) = visit_admitted_namespaces_in(
            reader,
            &memory,
            |outcome| panic!("unexpected outcome: {outcome:?}"),
            |_, _| {
                visited += 1;
                assert_eq!(memory.retained_bytes(), routed_retained);
                Ok(ControlFlow::<()>::Continue(()))
            },
        )
        .unwrap() else {
            panic!("root projection stopped");
        };
        assert_eq!(visited, 1);
        assert_eq!(memory.retained_bytes(), root_retained);
        assert!(matches!(complete, ControlFlow::Continue(ref root) if root.root() == expected));
        drop(complete);
        assert_eq!(memory.retained_bytes(), 32);
        let ControlFlow::Continue(stopped) = visit_admitted_namespaces_in(
            reader,
            &memory,
            |outcome| panic!("unexpected outcome: {outcome:?}"),
            |namespace, _| {
                assert_eq!(memory.retained_bytes(), routed_retained);
                Ok(ControlFlow::Break(namespace))
            },
        )
        .unwrap() else {
            panic!("root projection stopped");
        };
        assert!(matches!(stopped, ControlFlow::Break(_)));
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn revision_outcome_reads_borrow_large_metadata_on_readers_and_writers() {
        let (_directory, store, expected, header) =
            crate::derived::tests::support::pending_header_catalogue(1_000);
        let bytes = precision_project_format::encode_record(&header).unwrap();
        assert!(bytes.len() > 16 * 1024);
        drop(bytes);
        drop(header);
        let reader = store.read().unwrap();
        assert_borrowed_outcomes(&reader, &expected, false);
        drop(reader);
        let writer = store.write().unwrap();
        assert_borrowed_outcomes(&writer, &expected, true);
    }

    fn assert_borrowed_outcomes(reader: &impl StoreRead, expected: &CatalogRoot, writing: bool) {
        let bounds = ResourceBounds::builder()
            .pass_memory_bytes(16 * 1024)
            .build();
        let allocations = allocation_counter::measure(|| {
            let (root, outcomes) = read_catalog_outcomes(reader, &bounds).unwrap();
            assert_eq!(root, *expected);
            assert!(outcomes.is_empty(), "{outcomes:?}");
        });
        eprintln!(
            "writer={writing} revision_outcome_allocation_peak_bytes={}",
            allocations.bytes_max
        );
        assert!(
            allocations.bytes_max <= bounds.limit(ResourceBound::PassMemory),
            "{allocations:?}"
        );
    }

    #[test]
    fn outcome_callbacks_follow_global_namespace_and_operation_order_across_families() {
        use crate::constants::STATE_TABLE;
        use crate::schema::{
            FamilyDescriptor, FamilyGeneration, LAYOUT_SELECTOR_KEY, LayoutSelector, NamespaceRoute,
        };
        use precision_binary_model::InputIdentity;
        use precision_project_format::encode_record;
        use precision_store::StoreWriter;
        use precision_store_redb::RedbStore;

        let directory = tempfile::tempdir().unwrap();
        let store = RedbStore::open(&directory.path().join("outcome-order.redb")).unwrap();
        let mut root = CatalogRoot {
            incarnation: InputIdentity::of_content(b"outcome-order"),
            revision: crate::Sequence::NONE,
            namespace_count: 3,
            cumulative_bytes: 0,
        };
        let mut namespaces = Vec::new();
        let mut writer = store.write().unwrap();
        let first = FamilyTables::of(FamilyGeneration::FIRST);
        writer
            .put(
                STATE_TABLE,
                LAYOUT_SELECTOR_KEY,
                &LayoutSelector::first().encode(),
            )
            .unwrap();
        for index in 0_u64..3 {
            let generation = FamilyGeneration::new(std::num::NonZeroU64::new(3 - index).unwrap());
            let tables = FamilyTables::of(generation);
            writer
                .put(
                    STATE_TABLE,
                    &FamilyDescriptor::key(generation),
                    &FamilyDescriptor::active(generation).encode(),
                )
                .unwrap();
            let (namespace, bytes) =
                super::super::editions::tests::production_fixture::write_large_pending_source(
                    &mut writer,
                    &tables,
                    index,
                );
            let key = super::super::keys::namespace_key(namespace);
            writer
                .put(
                    STATE_TABLE,
                    &NamespaceRoute::key(&key),
                    &NamespaceRoute::of(generation).encode(),
                )
                .unwrap();
            root.cumulative_bytes += bytes + super::super::route_bytes_of(namespace);
            namespaces.push(namespace);
        }
        namespaces.sort_unstable();
        writer
            .put(
                first.catalog().unwrap(),
                crate::derived::DERIVED_CATALOG_KEY,
                &encode_record(&root).unwrap(),
            )
            .unwrap();
        writer.commit().unwrap();
        let bounds = every_header_held(&store.read().unwrap(), &namespaces);
        assert_outcome_order(&store.read().unwrap(), &bounds, &root, &namespaces);
        assert_outcome_order(&store.write().unwrap(), &bounds, &root, &namespaces);
    }

    /// The bounds one byte under the pass memory that validates the first header of `namespaces`.
    fn every_header_held(reader: &impl StoreRead, namespaces: &[NamespaceId]) -> ResourceBounds {
        let bounds = |limit| ResourceBounds::builder().pass_memory_bytes(limit).build();
        let held = |limit| {
            let mut unverified = BTreeSet::new();
            let visited = visit_admitted_namespaces(
                reader,
                &bounds(limit),
                |outcome| {
                    if outcome.operation == super::super::UnverifiedOperation::HeaderValidation {
                        unverified.insert(outcome.namespace);
                    }
                    Ok(())
                },
                |_, _| Ok(()),
            );
            visited.is_ok() && unverified.iter().eq(namespaces)
        };
        let mut low = 1;
        while !held(low) {
            low *= 2;
        }
        let mut high = low * 2;
        while held(high) {
            low = high;
            high *= 2;
        }
        while low + 1 < high {
            let middle = low + (high - low) / 2;
            if held(middle) {
                low = middle;
            } else {
                high = middle;
            }
        }
        bounds(low)
    }

    fn assert_outcome_order(
        reader: &impl StoreRead,
        bounds: &ResourceBounds,
        root: &CatalogRoot,
        namespaces: &[NamespaceId],
    ) {
        let mut emitted = Vec::new();
        let actual = visit_admitted_namespaces(
            reader,
            bounds,
            |outcome| {
                emitted.push(outcome);
                Ok(())
            },
            |namespace, _| panic!("held metadata served: {namespace:?}"),
        )
        .unwrap();
        assert_eq!(actual, *root);
        assert!(
            emitted.windows(2).all(|pair| pair[0] < pair[1]),
            "{emitted:?}"
        );
        assert_eq!(
            emitted
                .iter()
                .map(|outcome| outcome.namespace)
                .collect::<Vec<_>>(),
            namespaces
                .iter()
                .flat_map(|namespace| [*namespace; 2])
                .collect::<Vec<_>>(),
            "the two distinct header measures of each namespace follow each other"
        );
        let limit = bounds.limit(precision_resource_bounds::ResourceBound::PassMemory);
        for outcome in &emitted {
            assert_eq!(
                outcome.operation,
                super::super::UnverifiedOperation::HeaderValidation
            );
            assert_eq!(outcome.limit, limit);
            assert!(
                matches!(outcome.figure, super::super::UnverifiedFigure::LowerBound(bytes) if bytes > limit)
            );
        }
        let (_, collected) = read_catalog_outcomes(reader, bounds).unwrap();
        assert_eq!(emitted, collected.into_iter().collect::<Vec<_>>());
        assert_stopped_deliveries(reader, bounds, root, &emitted);
        assert_streamed_identity(reader, bounds, root, &emitted);
    }

    /// Stops the census at each outcome, then completes it, without retained bytes.
    fn assert_stopped_deliveries(
        reader: &impl StoreRead,
        bounds: &ResourceBounds,
        root: &CatalogRoot,
        emitted: &[NamespaceUnverified],
    ) {
        let memory = ScopedMemory::new(bounds);
        for stop in 1..=emitted.len() {
            let mut delivered = 0;
            let ControlFlow::Continue(stopped) = visit_admitted_namespaces_in(
                reader,
                &memory,
                |entry| {
                    delivered += 1;
                    if delivered == stop {
                        Ok(ControlFlow::Break(entry))
                    } else {
                        Ok(ControlFlow::Continue(()))
                    }
                },
                |namespace, _| panic!("held metadata served: {namespace:?}"),
            )
            .unwrap() else {
                panic!("root projection stopped");
            };
            assert!(
                matches!(stopped, ControlFlow::Break(ref actual) if *actual == emitted[stop - 1]),
                "{stopped:?}"
            );
            assert_eq!(delivered, stop);
            assert_eq!(memory.retained_bytes(), 0);
        }
        let ControlFlow::Continue(completed) = visit_admitted_namespaces_in(
            reader,
            &memory,
            |_| Ok(ControlFlow::<NamespaceUnverified>::Continue(())),
            |namespace, _| panic!("held metadata served: {namespace:?}"),
        )
        .unwrap() else {
            panic!("root projection stopped");
        };
        assert!(
            matches!(completed, ControlFlow::Continue(ref actual) if actual.root() == root),
            "{completed:?}"
        );
        drop(completed);
        assert_eq!(memory.retained_bytes(), 0);
        let mut callbacks = 0;
        let refused = visit_admitted_namespaces(
            reader,
            bounds,
            |_| {
                callbacks += 1;
                Err(DerivedError::RevisionExhausted.into())
            },
            |namespace, _| panic!("held metadata served: {namespace:?}"),
        );
        assert!(matches!(
            refused,
            Err(JournalError::Derived(DerivedError::RevisionExhausted))
        ));
        assert_eq!(callbacks, 1);
    }

    /// Hashes the same outcomes into the view identity while they are delivered.
    fn assert_streamed_identity(
        reader: &impl StoreRead,
        bounds: &ResourceBounds,
        root: &CatalogRoot,
        emitted: &[NamespaceUnverified],
    ) {
        let selected = SelectedAnalysisSet::default();
        let parent = ScopedMemory::new(bounds);
        let budget = super::super::catalog_identity::CensusBudget::new(bounds, &parent);
        let memory = ScopedMemory::new(&budget);
        let mut streamed = Vec::new();
        let ControlFlow::Continue((actual_root, identity)) =
            super::super::catalog_identity::census_identity_in(
                reader,
                &selected,
                &memory,
                |entry| {
                    streamed.push(entry);
                    Ok(ControlFlow::Continue(()))
                },
                |namespace, _| panic!("held metadata served: {namespace:?}"),
            )
            .unwrap()
        else {
            panic!("catalogue census stopped");
        };
        assert_eq!(streamed.len(), emitted.len());
        assert!(streamed.windows(2).all(|pair| pair[0] < pair[1]));
        for (without_hash, with_hash) in emitted.iter().zip(&streamed) {
            if without_hash.operation == super::super::UnverifiedOperation::HeaderValidation {
                eprintln!("census_without_hash={without_hash:?} census_with_hash={with_hash:?}");
                assert_ne!(
                    without_hash.figure, with_hash.figure,
                    "the live hash must share the header source account"
                );
            }
        }
        let expected = precision_project_format::encode_identity(&(
            Vec::<precision_claims::SelectedAnalysis>::new(),
            &streamed,
        ))
        .unwrap();
        assert_eq!(
            identity,
            precision_binary_model::InputIdentity::of_content(&expected)
        );
        let ControlFlow::Continue(actual_root) = actual_root.into_inner().unwrap() else {
            panic!("root completion stopped");
        };
        assert_eq!(&actual_root, root);
        assert_eq!(memory.retained_bytes(), 0);
        assert!(parent.retained_bytes() > 0);
        drop(budget);
        assert_eq!(parent.retained_bytes(), 0);
        let ControlFlow::Continue(read) = read_catalog_view(
            reader,
            &crate::derived::header_only_parts(),
            &selected,
            bounds,
        )
        .unwrap() else {
            panic!("catalogue view stopped");
        };
        assert_eq!(read.view, identity);
        assert_eq!(
            read.catalog.unverified.into_iter().collect::<Vec<_>>(),
            streamed
        );
        let ControlFlow::Continue((actual_root, current, _)) =
            super::super::read_catalog_identity(reader, &selected, bounds).unwrap()
        else {
            panic!("catalogue identity stopped");
        };
        assert_eq!(actual_root, *root);
        assert_eq!(current, identity);
    }
}
