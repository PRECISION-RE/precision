//! Required lifecycle changes fit their legal reserve before any durable effect.

use precision_binary_model::InputIdentity;
use precision_claims::NamespaceId;
use precision_resource_bounds::ResourceBounds;
use precision_store::Store;

use super::support::{commit_catalogue, pending_header_catalogue};
use crate::JournalError;
use crate::derived::storage::{WriteIntent, advance, read_catalog_view};
use crate::derived::{DerivedError, NamespaceState, PendingCause, header_only_parts};

#[test]
fn a_required_write_that_stores_a_state_beyond_the_reserve_of_its_header_is_refused_and_stores_nothing()
 {
    let (_directory, store, _, header) = pending_header_catalogue(0);
    let bounds = ResourceBounds::default();
    let namespace = header.recipe.namespace().unwrap();
    let before = precision_fixtures::all_table_rows(&store);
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
        .set_state(NamespaceState::Pending {
            cause: PendingCause::Cycle {
                namespaces: (0..40)
                    .map(|index| NamespaceId::new(InputIdentity::of_content(&[index])))
                    .collect(),
            },
        });
    advance(&mut after).unwrap();
    let refused = commit_catalogue(&store, &view, &after, &bounds, WriteIntent::mandatory());
    assert!(
        matches!(refused,
        Err(JournalError::Derived(DerivedError::RequiredSlotBeyondReserve { namespace: named, .. }))
        if named == namespace),
        "{refused:?}"
    );
    assert_eq!(
        precision_fixtures::all_table_rows(&store),
        before,
        "the refused transition preserves every table, key and original value"
    );
}
