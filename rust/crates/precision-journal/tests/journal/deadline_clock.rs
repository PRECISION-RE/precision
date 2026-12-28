//! The journal measures its review deadlines on the clock it was opened with.

use precision_clock::{Clock, SteppingClock};
use precision_journal::{DerivedError, Journal, JournalError};
use precision_pass_host::PassStop;
use precision_resource_bounds::ResourceBounds;
use precision_store::Store;
use precision_store_redb::RedbStore;
use std::sync::Arc;
use std::time::Duration;

fn journal_on(bounds: ResourceBounds) -> (tempfile::TempDir, Journal<RedbStore>) {
    let directory = tempfile::tempdir().unwrap();
    let clock = Arc::new(SteppingClock::new(Duration::from_secs(1)));
    let store = RedbStore::open(&directory.path().join("journal.redb")).unwrap();
    let memory = precision_resource_bounds::ScopedMemory::new(&bounds);
    let journal = Journal::open_with_clock(
        store,
        directory.path(),
        bounds,
        clock as Arc<dyn Clock>,
        &memory,
        &|| Ok(()),
    )
    .unwrap()
    .continue_value()
    .expect("open completed");
    (directory, journal)
}

#[test]
fn current_conflicts_refuses_once_the_journal_clock_spends_the_budget() {
    let (_directory, journal) =
        journal_on(ResourceBounds::builder().pass_time_budget_ms(1).build());
    let snapshot = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");

    let error = snapshot.current_conflicts().unwrap_err();

    assert!(matches!(
        error,
        JournalError::Derived(DerivedError::Graph(PassStop::DeadlineReached))
    ));
}

#[test]
fn current_conflicts_is_accepted_while_the_journal_clock_stays_within_the_budget() {
    let (_directory, journal) = journal_on(ResourceBounds::default());
    let snapshot = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");

    assert_eq!(
        snapshot
            .current_conflicts()
            .unwrap()
            .continue_value()
            .expect("conflict query completed")
            .len(),
        0
    );
}
