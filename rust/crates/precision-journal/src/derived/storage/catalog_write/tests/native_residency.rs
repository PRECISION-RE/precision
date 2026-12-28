//! Measurements of the actual immutable catalogue writer with the file-backed Redb adapter.

use std::path::Path;
use std::time::{Duration, Instant};

use allocation_counter::AllocationInfo;
use precision_claims::{Claim, NamespaceId};
use precision_store::{KeyValue, TableName};
use precision_store_redb::{RedbStore, RedbWriter};

use super::{
    BTreeMap, CatalogWrite, Cell, ControlFlow, DerivedCatalog, JournalError, RecordingAdmission,
    ResourceBound, ResourceBounds, RunAttestation, ScopedMemory, Store, WriteIntent, WriteObserver,
    all_kinds_candidate, baseline_catalog_with, commit, divergent_without, proposed,
    selected_tables, snapshot, with_catalog_changes_in,
};
use crate::derived::storage::editions::tests::item_fixture::large_comment_claim;

type Snapshot = BTreeMap<String, Vec<KeyValue>>;

#[derive(Default)]
pub(super) struct ReserveProbe {
    totals: Cell<ReserveTotals>,
}

#[derive(Clone, Copy, Default)]
struct ReserveTotals {
    calls: u64,
    payload_bytes: u64,
    largest_payload_bytes: u64,
    heap_allocated_bytes: u64,
    largest_heap_increase: u64,
}

impl ReserveProbe {
    pub(super) fn observe<T>(&self, length: usize, operation: impl FnOnce() -> T) -> T {
        let (outcome, allocation, _) = measure(operation);
        let mut totals = self.totals.get();
        totals.calls += 1;
        totals.payload_bytes += length as u64;
        totals.largest_payload_bytes = totals.largest_payload_bytes.max(length as u64);
        totals.heap_allocated_bytes += allocation.bytes_total;
        totals.largest_heap_increase = totals.largest_heap_increase.max(allocation.bytes_max);
        self.totals.set(totals);
        outcome
    }
}

fn measure<T>(operation: impl FnOnce() -> T) -> (T, AllocationInfo, Duration) {
    let mut outcome = None;
    let started = Instant::now();
    let allocation = allocation_counter::measure(|| outcome = Some(operation()));
    (
        outcome.expect("the measured operation ran"),
        allocation,
        started.elapsed(),
    )
}

struct Witness<'store> {
    store: &'store RedbStore,
    path: &'store Path,
    namespace: NamespaceId,
    root_table: TableName<'store>,
    started: Instant,
}

impl Witness<'_> {
    fn phase(&self, name: &str, writer: Option<&RedbWriter>) {
        let cache_bytes = self.store.native_cache_bytes();
        let file_bytes = self.path.metadata().unwrap().len();
        // Inspect allocation after sampling the cache, since the engine can read pages while computing stats.
        let (allocated_pages, page_size_bytes) = match writer {
            Some(writer) => writer.native_page_usage().unwrap(),
            None => self.store.write().unwrap().native_page_usage().unwrap(),
        };
        eprintln!(
            "redb_phase name={name} elapsed_us={} cache_bytes={cache_bytes} allocated_pages={allocated_pages} page_size_bytes={page_size_bytes} file_bytes={file_bytes}",
            self.started.elapsed().as_micros(),
        );
        // Give the isolated external working-set sampler a stable interval at each phase boundary.
        std::thread::sleep(Duration::from_millis(350));
    }

    fn write_edition(
        &self,
        before: &DerivedCatalog,
        after: &DerivedCatalog,
        commit_edition: bool,
    ) -> Snapshot {
        let (staged_phase, finished_phase) = if commit_edition {
            ("B-staged", "B-committed")
        } else {
            ("C-staged", "C-abandoned")
        };
        let admission = RecordingAdmission {
            bounds: ResourceBounds::default(),
            peak: Cell::new(0),
        };
        let memory = ScopedMemory::new(&admission);
        let _sibling = memory.reserve(64).unwrap();
        let probe = ReserveProbe::default();
        let write_count = Cell::new(0);
        let inside_root = Cell::new(false);
        let writer = WriteObserver {
            inner: self.store.write().unwrap(),
            root_table: self.root_table,
            inside_root: &inside_root,
            census_tap: None,
            successor_staged: None,
            writes: &write_count,
            reserve_probe: Some(&probe),
        };
        let attestation = RunAttestation::default();
        let mut staged = None;
        let outcome = with_catalog_changes_in(
            writer,
            CatalogWrite::builder()
                .before(before)
                .after(after)
                .bounds(&admission.bounds)
                .admission(&admission)
                .intent(WriteIntent::optional())
                .publication((self.namespace, &attestation))
                .build(),
            &memory,
            &mut || Ok(()),
            |writer| {
                self.phase(staged_phase, Some(&writer.inner));
                let rows = probe.totals.get();
                assert!(rows.calls > 0);
                assert!(rows.heap_allocated_bytes >= rows.payload_bytes);
                eprintln!(
                    "journal_stage phase={staged_phase} ledger_peak_bytes={} ledger_live_bytes={} pass_limit_bytes={} writes={} reserve_calls={} reserve_payload_bytes={} reserve_largest_payload_bytes={} engine_reserve_heap_total_bytes={} engine_largest_single_reserve_heap_increase_bytes={}",
                    admission.peak.get(),
                    memory.retained_bytes(),
                    admission.bounds.limit(ResourceBound::PassMemory),
                    write_count.get(),
                    rows.calls,
                    rows.payload_bytes,
                    rows.largest_payload_bytes,
                    rows.heap_allocated_bytes,
                    rows.largest_heap_increase,
                );
                staged = Some(snapshot(&writer));
                let (result, allocation, elapsed) = if commit_edition {
                    measure(|| commit(writer))
                } else {
                    measure(|| {
                        drop(writer);
                        Err(JournalError::NamespaceRouteMissing)
                    })
                };
                eprintln!(
                    "native_finish phase={finished_phase} elapsed_us={} heap_total_bytes={} heap_increase_bytes={} heap_change_bytes={}",
                    elapsed.as_micros(),
                    allocation.bytes_total,
                    allocation.bytes_max,
                    allocation.bytes_current,
                );
                result
            },
        );
        if commit_edition {
            assert!(
                matches!(outcome, Ok(ControlFlow::Continue(()))),
                "{outcome:?}"
            );
        } else {
            assert!(
                matches!(outcome, Err(JournalError::NamespaceRouteMissing)),
                "{outcome:?}"
            );
        }
        assert_eq!(memory.retained_bytes(), 64);
        self.phase(finished_phase, None);
        staged.expect("the real writer staged a catalogue")
    }
}

#[test]
#[ignore = "isolated native measurement with an external working-set sampler"]
fn native_redb_residency_during_catalogue_commit_and_abandonment() {
    let started = Instant::now();
    let mut original = all_kinds_candidate();
    let large_claim = large_comment_claim();
    let large_claim_id = large_claim.id();
    let large_claim_bytes = precision_project_format::encode_record(&large_claim)
        .unwrap()
        .len();
    original.claims.push(large_claim);
    original.claims.sort_by_key(Claim::id);
    let omitted: Vec<_> = original
        .claims
        .iter()
        .enumerate()
        .filter_map(|(index, claim)| (claim.id() != large_claim_id).then_some(index))
        .take(2)
        .collect();
    let [omitted_in_b, omitted_in_c] = omitted[..] else {
        panic!("the witness needs two distinct changes")
    };
    let (directory, store, a, original) = baseline_catalog_with(original);
    let b = proposed(&a, divergent_without(&original, omitted_in_b));
    let c = proposed(&b, divergent_without(&original, omitted_in_c));
    let path = directory.path().join("state.redb");
    let reader_a = store.read().unwrap();
    let tables = selected_tables(&reader_a).unwrap();
    let state_a = snapshot(&reader_a);
    let witness = Witness {
        store: &store,
        path: &path,
        namespace: original.recipe.namespace().unwrap(),
        root_table: tables.catalog().unwrap(),
        started,
    };
    eprintln!(
        "redb_witness pid={} large_claim_bytes={large_claim_bytes}",
        std::process::id()
    );
    witness.phase("A-held", None);

    let staged_b = witness.write_edition(&a, &b, true);
    let state_b = snapshot(&store.read().unwrap());
    assert_ne!(state_b, state_a);
    assert_eq!(state_b, staged_b);
    assert_eq!(snapshot(&reader_a), state_a);
    for table in [
        tables.items().unwrap(),
        tables.owners().unwrap(),
        tables.elements().unwrap(),
    ] {
        let held = &state_a[table.as_str()];
        let published = &state_b[table.as_str()];
        assert_ne!(held.len(), 0);
        assert!(published.len() > held.len());
        assert!(held.iter().all(|row| published.contains(row)));
    }

    let staged_c = witness.write_edition(&b, &c, false);
    assert_ne!(staged_c, state_b);
    assert_eq!(snapshot(&reader_a), state_a);
    assert_eq!(snapshot(&store.read().unwrap()), state_b);
    drop(reader_a);
    witness.phase("A-released", None);
    drop(store);
    let reopened = RedbStore::open(&path).unwrap();
    assert_eq!(snapshot(&reopened.read().unwrap()), state_b);
    eprintln!("redb_witness durable=B original_snapshot=A abandoned=C");
}
