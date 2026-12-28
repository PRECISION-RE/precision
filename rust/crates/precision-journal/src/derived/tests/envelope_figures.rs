//! The reserve of a header is per header: a slot beyond its reserve is reported, counts for what it holds, and is never
//! room for new output.

use precision_binary_model::InputIdentity;
use precision_claims::NamespaceId;
use precision_resource_bounds::ResourceBounds;
use precision_store::Store;

use super::support::{commit_catalogue, pending_header_catalogue};
use crate::derived::storage::{WriteIntent, advance, read_catalog_view};
use crate::derived::usage::{Envelope, Measures};
use crate::derived::{
    CatalogFigure, CatalogUsage, DerivedError, NamespaceState, PendingCause, admit_growth,
    header_only_parts, measure,
};

/// Namespaces a cycle names, far more than the one header the catalogue holds.
const CYCLE_MEMBERS: u8 = 40;

/// The state of a header caught in a cycle that names `CYCLE_MEMBERS` namespaces.
fn wide_cycle() -> NamespaceState {
    NamespaceState::Pending {
        cause: PendingCause::Cycle {
            namespaces: (0..CYCLE_MEMBERS)
                .map(|index| NamespaceId::new(InputIdentity::of_content(&[index])))
                .collect(),
        },
    }
}

/// A store holding one header whose cycle names more namespaces than the catalogue holds: the state the catalogue is
/// left in when the namespaces of the cycle were sealed or fenced after the cycle was recorded.
fn a_cycle_wider_than_the_catalogue() -> (
    tempfile::TempDir,
    precision_store_redb::RedbStore,
    crate::derived::storage::NamespaceHeader,
) {
    let (directory, store, _, mut header) = pending_header_catalogue(0);
    let bounds = ResourceBounds::default();
    let namespace = header.recipe.namespace().unwrap();
    let std::ops::ControlFlow::Continue(read) = read_catalog_view(
        &store.read().unwrap(),
        &header_only_parts(),
        &precision_claims::SelectedAnalysisSet::default(),
        &bounds,
    )
    .unwrap() else {
        panic!("catalogue view stopped");
    };
    let view = read.catalog;
    let mut after = view.clone();
    after
        .namespaces
        .get_mut(&namespace)
        .unwrap()
        .set_state(wide_cycle());
    advance(&mut after).unwrap();
    commit_catalogue(&store, &view, &after, &bounds, WriteIntent::optional()).unwrap();
    header.state = wide_cycle();
    (directory, store, header)
}

fn usage_of(store: &precision_store_redb::RedbStore) -> CatalogUsage {
    let std::ops::ControlFlow::Continue(usage) =
        measure(&store.read().unwrap(), &ResourceBounds::default()).unwrap()
    else {
        panic!("unexpected stop")
    };
    usage
}

fn measures_of(usage: &CatalogUsage) -> Measures {
    Measures {
        namespaces: usage.header_rows(),
        bytes: usage.actual_bytes(),
        lifecycle: usage.lifecycle_bytes,
        reserve: usage.reserved_lifecycle_bytes,
    }
}

#[test]
fn a_slot_beyond_the_reserve_of_its_header_is_reported_and_counts_for_what_it_holds() {
    let (_directory, store, header) = a_cycle_wider_than_the_catalogue();
    let envelope = Envelope::new().unwrap();
    let figure = envelope.figure(&header, 1).unwrap();
    assert!(
        figure.slot > figure.reserve,
        "the fixture holds a slot beyond its reserve: {figure:?}"
    );

    let usage = usage_of(&store);

    assert_eq!(
        usage.out_of_envelope_bytes,
        figure.slot - figure.reserve,
        "the excess of the one header is what the figure reports"
    );
    assert_eq!(
        usage.reserved_lifecycle_bytes,
        figure.slot + envelope.root(),
        "the reserved bytes count the slot for what it holds, the reserve of the root beside it"
    );
}

#[test]
fn an_optional_publication_that_fits_only_by_the_excess_of_a_slot_is_declined() {
    let (_directory, store, _) = a_cycle_wider_than_the_catalogue();
    let usage = usage_of(&store);
    let before = measures_of(&usage);
    assert!(usage.out_of_envelope_bytes >= 2, "{usage:?}");
    // The byte limit sits where the reserved bytes would hold if the excess were room: one byte of output above it.
    let limit = usage.reserved_bytes() - usage.out_of_envelope_bytes + 1;
    let bounds = ResourceBounds::builder()
        .derived_cache_size_bytes(limit)
        .build();
    let grows_by_one_byte = Measures {
        bytes: before.bytes + 1,
        ..before
    };

    let refused = admit_growth(&bounds, &before, &grows_by_one_byte);

    match refused {
        Err(DerivedError::CatalogOverLimit(refusal)) => {
            assert_eq!(refusal.figure, CatalogFigure::ReservedBytes);
            assert_eq!(refusal.configured_limit, limit);
            assert_eq!(refusal.ceiling, usage.reserved_bytes());
        }
        other => panic!("the excess is protected old usage, never room: {other:?}"),
    }
    // The scenario is the one the credit would admit: with the reserve counted for the header instead of its slot,
    // the same write fits.
    let minted = Measures {
        reserve: before.reserve - usage.out_of_envelope_bytes,
        ..before
    };
    assert!(
        admit_growth(
            &bounds,
            &minted,
            &Measures {
                bytes: minted.bytes + 1,
                ..minted
            }
        )
        .is_ok(),
        "the fixture would let a credit admit the write"
    );
}
