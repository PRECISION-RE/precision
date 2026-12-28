//! Read a private copy of a closed catalogue from the packaged analysis run.
//! The record comparison includes the canonical check. The purge runs on another copy.

use std::time::Instant;

use precision_claims::{Claim, resolve};
use precision_journal::DerivedDiscard;
use precision_project_format::{decode_record, encode_record};
use precision_resource_bounds::ResourceBounds;
use precision_store::{Store, StoreWriter};
use precision_store_redb::RedbStore;

use crate::common::{Project, open_journal};

fn copy_store() -> (tempfile::TempDir, RedbStore) {
    let source = std::env::var_os("CATALOGUE_MEASUREMENT_STORE")
        .expect("supply the closed state.redb of a selected packaged analysis");
    let directory = tempfile::tempdir().unwrap();
    let path = Project::store_path(&directory);
    assert!(std::fs::copy(source, &path).unwrap() > 0);
    let store = RedbStore::open(&path).unwrap();
    (directory, store)
}

fn measure<T>(operation: &str, run: impl FnOnce() -> T) -> T {
    let mut result = None;
    let start = Instant::now();
    let allocation = allocation_counter::measure(|| result = Some(run()));
    let elapsed = start.elapsed();
    println!(
        "operation={operation} elapsed_ns={} peak_allocation_bytes={} total_allocation_bytes={}",
        elapsed.as_nanos(),
        allocation.bytes_max,
        allocation.bytes_total
    );
    result.unwrap()
}

#[test]
#[ignore = "requires a closed store from a packaged run with one selected native analysis"]
fn selected_rows_and_the_same_claims_in_one_record_resolve_identically() {
    let (directory, store) = copy_store();
    let journal = measure("open", || {
        open_journal(store, directory.path(), ResourceBounds::default())
            .unwrap()
            .continue_value()
            .expect("journal opening completed")
    });
    let snapshot = measure("selected-snapshot", || {
        journal
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("snapshot completed")
    });
    let manifest = snapshot.manifest();
    assert_eq!(manifest.selected_analysis().len(), 1);
    let claims = snapshot.borrowed_current_claims();
    assert_ne!(claims, []);
    let resolved = measure("resolve-rows", || snapshot.resolution());
    let record = encode_record(&claims).unwrap();
    let decoded: Vec<Claim> = measure("decode-one", || decode_record(&record).unwrap());
    assert_eq!(decoded, claims);
    let compared = measure("resolve-one", || {
        resolve(&decoded, manifest.policy(), manifest.inputs())
    });
    assert_eq!(resolved, compared);
    println!(
        "claims={} record_bytes={} resolved_facts={}",
        claims.len(),
        record.len(),
        resolved.facts().len()
    );
}

#[test]
#[ignore = "requires a closed store from a packaged run with native rows"]
fn purging_the_packaged_catalogue_discards_its_rows_once() {
    let (directory, store) = copy_store();
    let removed = measure("purge", || {
        let mut writer = store.write().unwrap();
        let removed = DerivedDiscard::purge(&mut writer).unwrap();
        writer.commit().unwrap();
        removed
    });
    assert!(removed.items > 0 && removed.owners > 0);
    println!(
        "discarded={} items={} owners={} cache_results={}",
        removed.rows(),
        removed.items,
        removed.owners,
        removed.cache_results
    );
    drop(store);
    let reopened = RedbStore::open(&Project::store_path(&directory)).unwrap();
    let mut writer = reopened.write().unwrap();
    assert_eq!(
        DerivedDiscard::purge(&mut writer).unwrap(),
        DerivedDiscard::default()
    );
}
