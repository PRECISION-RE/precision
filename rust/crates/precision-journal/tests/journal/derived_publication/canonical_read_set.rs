//! A canonical append reads, of a retained Current namespace it does not select, its header and its read rows only.

use precision_journal::AppendRequest;
use precision_resource_bounds::ResourceBounds;
use precision_store::{Store, TableName};

use super::counting_store::{
    CLAIM_KIND_TAG, CountingStore, READ_KIND_TAG, REFERENCE_KIND_TAG, REFUSAL_KIND_TAG,
    RETURN_QUERY_KIND_TAG, RETURN_READ_KIND_TAG, item_kind_tags_copied,
    item_kind_tags_materialized, item_kind_tags_read, row_read,
};
use super::support::{call_then_memory_code, publish_unselected};
use crate::common::{Project, assert_edit, name_claim, person};

#[test]
fn a_canonical_append_reads_no_claim_or_qualification_row_of_an_unselected_current_namespace() {
    let project = Project::new();
    let Project { directory, journal } = project;
    drop(journal);
    let store = CountingStore::open(&Project::store_path(&directory)).unwrap();
    let read_keys = store.read_keys.clone();
    let copied_rows = store.copied_rows.clone();
    let journal = crate::common::open_journal(store, directory.path(), ResourceBounds::default())
        .unwrap()
        .continue_value()
        .expect("open completed");
    let (unselected, claim_count) = publish_unselected(&journal, &call_then_memory_code());
    assert!(
        claim_count > 0,
        "the fixture must hold claim rows, or the read-set assertion is vacuous"
    );
    publish_unselected(&journal, &[0x90, 0xc3]);
    publish_unselected(&journal, &[0x90, 0x90, 0xc3]);
    read_keys.lock().unwrap().clear();
    copied_rows.lock().unwrap().clear();
    let claim = name_claim(
        1,
        "canonical-read-set",
        precision_claims::SourceClass::DebugInformation,
    );
    let (outcome, materialized, parts) =
        precision_journal::item_materialization_probe::capture(|| {
            journal.append(
                &AppendRequest::builder()
                    .attribution(person())
                    .edits(vec![assert_edit(&claim)])
                    .build(),
            )
        });
    assert!(outcome.unwrap().is_continue());
    let digest = unselected.identity().digest().to_vec();
    let read_tags = item_kind_tags_read(&read_keys, &digest);
    assert!(
        read_tags.contains(&CLAIM_KIND_TAG),
        "original claims were not validated"
    );
    let materialized_tags = item_kind_tags_materialized(&materialized, &digest);
    assert!(
        parts
            .iter()
            .any(|(namespace, _, _, _)| *namespace == unselected)
    );
    assert!(
        parts
            .iter()
            .filter(|(namespace, _, _, _)| *namespace == unselected)
            .all(|(_, claims, _, qualification)| !claims && !qualification)
    );
    let copied_tags = item_kind_tags_copied(&copied_rows, &digest);
    for forbidden in [
        CLAIM_KIND_TAG,
        REFERENCE_KIND_TAG,
        RETURN_READ_KIND_TAG,
        RETURN_QUERY_KIND_TAG,
        REFUSAL_KIND_TAG,
    ] {
        assert!(
            !materialized_tags.contains(&forbidden) && !copied_tags.contains(&forbidden),
            "the canonical append materialized rows of kind {forbidden} of an unselected Current namespace"
        );
    }
    assert!(materialized_tags.iter().all(|tag| *tag == READ_KIND_TAG));
    let snapshot = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    let held = &snapshot.complete_catalog_for_tests().namespaces[&unselected];
    assert!(held.claims().is_none());
    assert!(held.qualification().is_none());
    assert!(
        row_read(
            &read_keys,
            TableName::new("derived-namespaces-g1").unwrap(),
            &digest
        ),
        "the canonical append did not read the header of the unselected namespace, so the read-set assertion is vacuous"
    );
}
