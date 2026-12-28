//! A committed isolation is not successful admission until its verification reread succeeds.

use std::ops::ControlFlow;
use std::sync::Arc;

use precision_journal::{Journal, JournalError};
use precision_resource_bounds::{
    BoundDeclarations, BoundRole, ResourceBound, ResourceBoundError, ResourceBounds,
    ResourceRunError, RootResourceScope, ScopedMemory,
};
use precision_store::{Store as _, StoreError, StoreRead as _, StoreWriter as _, TableName};
use precision_store_redb::RedbStore;

use super::counting_store::CountingStore;
use super::support::publish_unselected;
use crate::common::Project;

fn project_without_its_initialized_root() -> tempfile::TempDir {
    let Project { directory, journal } = Project::new();
    drop(journal);
    let store = RedbStore::open(&Project::store_path(&directory)).unwrap();
    let mut writer = store.write().unwrap();
    let catalogue = TableName::new("derived-catalog-g1").unwrap();
    assert!(writer.get(catalogue, b"current").unwrap().is_some());
    writer.delete(catalogue, b"current").unwrap();
    writer.commit().unwrap();
    directory
}

#[test]
fn a_refused_reread_after_the_isolation_of_a_damaged_control_refuses_the_open() {
    let project = Project::new();
    let (namespace, _) = publish_unselected(&project.journal, &[0xc3]);
    let Project { directory, journal } = project;
    drop(journal);
    let path = Project::store_path(&directory);
    {
        let store = RedbStore::open(&path).unwrap();
        let mut writer = store.write().unwrap();
        writer
            .put(
                TableName::new("derived-namespaces-g1").unwrap(),
                namespace.identity().digest(),
                b"damaged control",
            )
            .unwrap();
        writer.commit().unwrap();
    }
    let store = CountingStore::open(&path).unwrap();
    let injection = store.fail_visits_after_commit.clone();
    let state_table = precision_journal::constants::STATE_TABLE.as_str();
    *injection.lock().unwrap() = Some(state_table.to_owned());
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let result = Journal::open(store, directory.path(), bounds, &memory, &|| Ok(()));
    assert!(matches!(result, Err(JournalError::Store(StoreError::Busy))));
    assert_eq!(
        *injection.lock().unwrap(),
        None,
        "the isolation was committed before the reread"
    );
    assert_eq!(memory.retained_bytes(), 0);
}

fn declarations() -> BoundDeclarations {
    let mut declarations = precision_pass_host::PassBudget::resource_declarations();
    declarations.declare(ResourceBound::PassMemory, BoundRole::Attestation);
    declarations
}

fn post_operation_debit(scope: &Arc<RootResourceScope>, bounds: &ResourceBounds) -> u64 {
    let ceiling = bounds.limit(ResourceBound::PassMemory);
    let usage =
        scope
            .owner()
            .resources()
            .check_usage(ResourceBound::PassMemory, &scope.memory(), ceiling);
    let Err(ResourceRunError::Resource(ResourceBoundError::LimitReached {
        bound: ResourceBound::PassMemory,
        attempted,
        limit,
    })) = usage
    else {
        panic!("exact completed-operation PassMemory debit required: {usage:?}");
    };
    assert_eq!(limit, ceiling);
    attempted - ceiling
}

#[test]
fn isolation_reread_finalizes_only_the_accepted_report_on_its_original_run() {
    let bounds = ResourceBounds::default();
    let declarations = declarations();
    let (reference, _reference_frame, scratch) =
        RootResourceScope::new(&bounds, &declarations, size_of::<RootResourceScope>(), 0).unwrap();
    drop(scratch);
    let baseline = post_operation_debit(&reference, &bounds);
    for accepted in [false, true] {
        let directory = project_without_its_initialized_root();
        let store = CountingStore::open(&Project::store_path(&directory)).unwrap();
        let injection = store.fail_visits_after_commit.clone();
        if !accepted {
            *injection.lock().unwrap() = Some(
                precision_journal::constants::STATE_TABLE
                    .as_str()
                    .to_owned(),
            );
        }
        let (scope, _frame, scratch) =
            RootResourceScope::new(&bounds, &declarations, size_of::<RootResourceScope>(), 0)
                .unwrap();
        drop(scratch);
        let run = scope.owner().resources();
        let memory = ScopedMemory::new(&run);
        let result = Journal::open(store, directory.path(), bounds, &memory, &|| Ok(()));
        if accepted {
            let Ok(ControlFlow::Continue(journal)) = result else {
                panic!("accepted isolation expected: {result:?}");
            };
            let reports = journal.family_isolations();
            assert_eq!(reports.len(), 1);
            drop(journal);
            drop(reports);
        } else {
            assert!(
                injection.lock().unwrap().is_none(),
                "the isolation commit armed the fault: {result:?}"
            );
            assert!(matches!(result, Err(JournalError::Store(StoreError::Busy))));
        }
        assert_eq!(memory.retained_bytes(), 0);
        drop(memory);
        let debit = post_operation_debit(&scope, &bounds);
        if accepted {
            assert!(debit > baseline);
        } else {
            assert_eq!(debit, baseline);
        }
    }
}

#[test]
fn isolation_reread_rejects_a_foreign_candidate_before_publishing_either_report() {
    let bounds = ResourceBounds::default();
    let declarations = declarations();
    let (reference, _reference_frame, temporary) =
        RootResourceScope::new(&bounds, &declarations, size_of::<RootResourceScope>(), 0).unwrap();
    drop(temporary);
    let baseline = post_operation_debit(&reference, &bounds);
    let (scope, _frame, temporary) =
        RootResourceScope::new(&bounds, &declarations, size_of::<RootResourceScope>(), 0).unwrap();
    drop(temporary);
    let run = scope.owner().resources();
    let memory = ScopedMemory::new(&run);
    let first = project_without_its_initialized_root();
    let second = project_without_its_initialized_root();
    let open = |directory: &tempfile::TempDir| {
        Journal::prepare_open_with_clock(
            CountingStore::open(&Project::store_path(directory)).unwrap(),
            directory.path(),
            bounds,
            Arc::new(precision_clock::SystemClock),
            &memory,
            &|| Ok(()),
        )
        .unwrap()
        .continue_value()
        .expect("prepared journal")
    };
    let (first, own) = open(&first);
    let (second, foreign) = open(&second);
    assert!(own.is_some() && foreign.is_some());
    let refused = first.publish_accepted_isolations([own, foreign]);
    assert!(matches!(
        refused,
        Err(JournalError::IsolationJournalMismatch)
    ));
    assert!(first.family_isolations().is_empty());
    assert!(second.family_isolations().is_empty());
    assert_eq!(memory.retained_bytes(), 0);
    assert_eq!(post_operation_debit(&scope, &bounds), baseline);
}
