//! Every read of a namespace header validates it against the pass memory before it is decoded, so a header that
//! became damaged after the open is refused by the bounded validation and not by an unbounded decode.

use precision_journal::{DerivedError, Journal, JournalError};
use precision_resource_bounds::ResourceBounds;
use precision_store::Store;

use super::support::{call_then_memory_code, publish_unselected};
use super::tampering_store::TamperingStore;
use crate::common::Project;

/// A header row nested far deeper than the validation admits, spelled as a document that is no header.
fn hostile_header() -> Vec<u8> {
    format!(
        "{{\"unknown\":{}0{}}}",
        "[".repeat(100_000),
        "]".repeat(100_000)
    )
    .into_bytes()
}

fn refused_by_validation(failure: &JournalError) -> bool {
    matches!(failure, JournalError::Derived(DerivedError::StoredRow(_)))
}

fn opened_over_a_published_namespace() -> (
    tempfile::TempDir,
    Journal<TamperingStore>,
    precision_claims::NamespaceId,
) {
    let project = Project::new();
    let (namespace, _) = publish_unselected(&project.journal, &call_then_memory_code());
    let Project { directory, journal } = project;
    drop(journal);
    let store = TamperingStore::open(&Project::store_path(&directory)).unwrap();
    let tamper = store.tamper.clone();
    let journal = crate::common::open_journal(store, directory.path(), ResourceBounds::default())
        .unwrap()
        .continue_value()
        .expect("open completed");
    tamper.arm("derived-namespaces-g1", hostile_header());
    (directory, journal, namespace)
}

#[test]
fn a_header_read_for_a_page_is_validated_before_it_is_decoded() {
    let (_directory, journal, namespace) = opened_over_a_published_namespace();

    let claims = journal
        .namespace_claims_page(namespace, None, None, 10)
        .unwrap_err();

    assert!(refused_by_validation(&claims), "{claims:?}");
}

#[test]
fn a_header_read_for_the_catalogue_view_is_validated_before_it_is_decoded() {
    let (_directory, journal, _) = opened_over_a_published_namespace();

    let headers = journal.selection_headers().unwrap_err();

    assert!(refused_by_validation(&headers), "{headers:?}");
}

#[test]
fn a_header_read_for_the_listing_is_validated_before_it_is_decoded() {
    let (_directory, journal, _) = opened_over_a_published_namespace();

    let listing = journal
        .namespace_summaries_page(None, None, 10)
        .unwrap_err();

    assert!(refused_by_validation(&listing), "{listing:?}");
}
