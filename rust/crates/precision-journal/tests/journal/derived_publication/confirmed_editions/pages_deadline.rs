use std::sync::Arc;
use std::time::Duration;

use precision_clock::SteppingClock;
use precision_fixtures::all_table_rows;
use precision_journal::{
    DerivedError, EvidenceKind, Journal, JournalError, NamespaceSource, PayloadPageRequest,
};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use precision_store::Store;
use precision_store_redb::RedbStore;

use super::publish;
use crate::common::Project;

#[test]
fn public_role_payload_pages_share_one_original_deadline_and_progress_with_more_time() {
    let project = Project::new();
    let (namespace, _) = publish(&project.journal, "payload-page-deadline", 0x20);
    let Project { directory, journal } = project;
    drop(journal);
    let path = Project::store_path(&directory);
    let store = RedbStore::open(&path).unwrap();
    let original = all_table_rows(&store);
    drop(store);
    for budget in [1, 32, 60_000] {
        let store = RedbStore::open(&path).unwrap();
        let bounds = ResourceBounds::builder()
            .pass_time_budget_ms(budget)
            .build();
        let memory = precision_resource_bounds::ScopedMemory::new(&bounds);
        let journal = Journal::open_with_clock(
            store,
            directory.path(),
            bounds,
            Arc::new(SteppingClock::new(Duration::from_millis(1))),
            &memory,
            &|| Ok(()),
        )
        .unwrap()
        .continue_value()
        .expect("open completed");
        for source in [NamespaceSource::Observed, NamespaceSource::Confirmed] {
            let claims = PayloadPageRequest::builder()
                .namespace(namespace)
                .source(source)
                .limit(16)
                .build();
            let result = journal.namespace_claims_page_from(&claims);
            if budget == 60_000 {
                assert_ne!(
                    result
                        .unwrap()
                        .continue_value()
                        .expect("page completed")
                        .unwrap()
                        .items,
                    [] as [precision_claims::Claim; 0]
                );
            } else {
                assert_deadline(&result.map(|_| ()), budget);
            }
            let rows = PayloadPageRequest::builder()
                .namespace(namespace)
                .source(source)
                .limit(16)
                .build();
            for kind in [
                EvidenceKind::Read,
                EvidenceKind::Reference,
                EvidenceKind::ReturnRead,
                EvidenceKind::ReturnQuery,
                EvidenceKind::Refusal,
            ] {
                let result = journal.namespace_rows_page_from(&rows, kind);
                if budget == 60_000 {
                    assert!(
                        !result
                            .unwrap()
                            .continue_value()
                            .expect("page completed")
                            .unwrap()
                            .items
                            .is_empty(),
                        "{source:?}/{kind:?}"
                    );
                } else {
                    assert_deadline(&result.map(|_| ()), budget);
                }
            }
        }
        if budget == 1 {
            let empty = PayloadPageRequest::builder()
                .namespace(namespace)
                .source(NamespaceSource::Confirmed)
                .limit(0)
                .build();
            assert_deadline(
                &journal.namespace_claims_page_from(&empty).map(|_| ()),
                budget,
            );
        }
        drop(journal);
        let store = RedbStore::open(&path).unwrap();
        assert_eq!(
            all_table_rows(&store),
            original,
            "read budget {budget} changed stored bytes"
        );
    }
}

fn assert_deadline(result: &Result<(), JournalError>, budget: u64) {
    assert!(
        matches!(
            result,
            Err(JournalError::Derived(DerivedError::Bound(
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassTimeBudget,
                    limit,
                    attempted,
                }
            ))) if *limit == budget && *attempted == budget + 1
        ),
        "{result:?}"
    );
}
