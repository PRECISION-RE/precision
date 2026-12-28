use precision_store::{BackendError, StoreError};

use super::{CommitState, Publication};

#[test]
fn an_overlapping_or_uncertain_commit_gives_no_snapshot_proof() {
    let state = CommitState::for_file();
    let initial = state.sample().unwrap();
    let publishing = state.0.write().unwrap();
    assert_eq!(state.sample(), None);
    drop(publishing);
    assert_eq!(state.sample(), Some(initial));
    *state.0.write().unwrap() = Publication::Uncertain;
    assert_eq!(state.sample(), None);
    assert!(matches!(
        state.begin(|| panic!("must refuse before asking the engine")),
        Err(StoreError::ReopenRequired)
    ));
}

#[test]
fn a_waiting_writer_reports_the_failed_commit_even_if_the_engine_also_refuses() {
    for state in [CommitState::default(), CommitState::for_file()] {
        let refused =
            || StoreError::Backend(BackendError::new(std::io::Error::other("previous I/O")));
        assert!(matches!(
            state.begin(|| Err(refused())),
            Err(StoreError::Backend(_))
        ));
        let result = state.begin(|| {
            // The previous writer completed its failed commit while this writer waited.
            *state.0.try_write().unwrap() = Publication::Uncertain;
            Err(refused())
        });
        assert!(matches!(result, Err(StoreError::ReopenRequired)));
        assert_eq!(state.sample(), None);
    }
}

#[cfg(feature = "fault-injection")]
#[test]
fn the_next_writer_keeps_the_reopen_instruction_after_a_real_disk_cut() {
    use precision_store::StoreWriter;
    use std::sync::Arc;

    let disk = crate::PowerCutDisk::new();
    let database = redb::Database::builder()
        .create_with_backend(disk.backend())
        .unwrap();
    let state = Arc::<CommitState>::default();
    let mut previous = crate::RedbWriter::new(database.begin_write().unwrap(), Arc::clone(&state));
    previous
        .put(precision_store::table_name!("sample"), b"key", b"value")
        .unwrap();

    // Put the failed commit exactly between the queued writer's admission and the engine's reply.
    let result = state.begin(|| {
        disk.cut_power_at_operation(disk.operations());
        assert!(previous.commit().is_err());
        assert!(disk.lost_power());
        let reply = database.begin_write().map_err(crate::access::backend);
        assert!(matches!(reply, Err(StoreError::Backend(_))));
        reply
    });
    assert!(matches!(result, Err(StoreError::ReopenRequired)));
}
