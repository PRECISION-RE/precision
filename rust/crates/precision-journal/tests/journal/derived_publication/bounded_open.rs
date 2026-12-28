//! The open verifies the derived catalogue row by row: no read of the open copies out a whole table or a whole
//! namespace at once.

use precision_resource_bounds::ResourceBounds;
use precision_store::Store;

use super::counting_store::{CountingStore, OwnedScans};
use super::support::{call_then_memory_code, publish_unselected};
use crate::common::Project;

/// The derived tables whose rows grow with the catalogue.
const GROWING_TABLES: [&str; 5] = [
    "derived-namespaces-g1",
    "derived-items-g1",
    "derived-owners-g1",
    "derived-elements-g1",
    "derived-attestations-g1",
];

/// The most rows any one owned scan copied out of any growing table.
fn largest_scan(scans: &OwnedScans) -> usize {
    scans
        .lock()
        .unwrap()
        .iter()
        .filter(|(table, _)| GROWING_TABLES.contains(&table.as_str()))
        .map(|(_, rows)| *rows)
        .max()
        .unwrap_or(0)
}

#[test]
fn the_open_copies_no_more_than_a_row_out_of_a_growing_table_at_once() {
    let project = Project::new();
    let (_, claim_count) = publish_unselected(&project.journal, &call_then_memory_code());
    publish_unselected(&project.journal, &[0x90, 0xc3]);
    publish_unselected(&project.journal, &[0x90, 0x90, 0xc3]);
    let Project { directory, journal } = project;
    drop(journal);
    assert!(
        claim_count > 1,
        "the fixture must hold several rows per table, or the bound is vacuous"
    );

    let store = CountingStore::open(&Project::store_path(&directory)).unwrap();
    let scans = store.owned_scans.clone();
    let journal = crate::common::open_journal(store, directory.path(), ResourceBounds::default())
        .unwrap()
        .continue_value()
        .expect("open completed");

    let summary = journal
        .analysis_summary()
        .unwrap()
        .continue_value()
        .expect("summary completed");
    assert_eq!(summary.namespace_count, 3);
    assert!(
        largest_scan(&scans) <= 1,
        "the open copied {} rows out of a growing table at once: {:?}",
        largest_scan(&scans),
        scans.lock().unwrap()
    );
}

#[test]
fn reading_every_part_of_the_catalogue_copies_no_more_than_a_row_out_of_a_growing_table_at_once() {
    let project = Project::new();
    publish_unselected(&project.journal, &call_then_memory_code());
    publish_unselected(&project.journal, &[0x90, 0xc3]);
    let Project { directory, journal } = project;
    drop(journal);
    let store = CountingStore::open(&Project::store_path(&directory)).unwrap();
    let scans = store.owned_scans.clone();
    let journal = crate::common::open_journal(store, directory.path(), ResourceBounds::default())
        .unwrap()
        .continue_value()
        .expect("open completed");
    scans.lock().unwrap().clear();

    let status = journal
        .complete_analysis_status_for_tests()
        .unwrap()
        .continue_value()
        .expect("status completed");

    assert!(
        status
            .arbitration
            .complete_catalog_for_tests()
            .namespaces
            .values()
            .any(|namespace| namespace.claims().is_some_and(|claims| claims.len() > 1)),
        "the catalogue was read with its claims, or the bound is vacuous"
    );
    assert!(
        largest_scan(&scans) <= 1,
        "the read copied {} rows out of a growing table at once: {:?}",
        largest_scan(&scans),
        scans.lock().unwrap()
    );
}
