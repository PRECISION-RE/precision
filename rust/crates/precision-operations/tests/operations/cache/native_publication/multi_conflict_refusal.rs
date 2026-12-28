//! One unreadable review file refuses only its own conflict; the other conflicts stay listable and reviewable.

use super::super::support::{counting_parts, open};
use super::review_provenance::{acknowledged_examined_evidence, seeded_qualified_conflict};
use crate::conflict_support::{journal_error, seeded};
use crate::support::{Workspace, human};
use precision_attribution::TrackingLevel;
use precision_claims::ConflictId;
use precision_journal::JournalError;
use precision_resource_bounds::ResourceBounds;
use std::sync::{Arc, atomic::AtomicUsize};

fn review_size(operations: &crate::support::TestOperations, conflict: ConflictId) -> u64 {
    let details = operations
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict details completed")
        .into_iter()
        .find(|item| item.id() == conflict)
        .unwrap();
    let acknowledgement = details.reviews()[0].acknowledgement();
    u64::try_from(
        precision_project_format::encode_record(acknowledgement)
            .unwrap()
            .len(),
    )
    .unwrap()
}

#[test]
fn an_unreadable_review_file_refuses_only_its_own_conflict() {
    let workspace = Workspace::new();
    let first_reviewer = human("multi-conflict", "alice");
    let plain_operations = seeded(&workspace, TrackingLevel::Complete);
    let plain = plain_operations
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict details completed")
        .remove(0);
    plain_operations
        .acknowledge_conflict(
            plain.id(),
            plain.current().unwrap().revision(),
            &first_reviewer,
        )
        .unwrap()
        .continue_value()
        .expect("conflict acknowledgement completed");
    plain_operations.end_session().unwrap();
    drop(plain_operations);
    let (native_operations, namespace, _original, native) = seeded_qualified_conflict(&workspace);
    let native_reviewer = human("multi-conflict", "bob");
    acknowledged_examined_evidence(&native_operations, namespace, &native, &native_reviewer);
    let plain_size = review_size(&native_operations, plain.id());
    let native_size = review_size(&native_operations, native.id());
    assert!(plain_size < native_size);
    native_operations.end_session().unwrap();
    drop(native_operations);

    let bounded = open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::builder()
            .project_record_size_bytes(native_size - 1)
            .build(),
    );
    let listing = bounded
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict details completed");
    assert_eq!(listing.len(), 2);
    let plain_listed = listing.iter().find(|item| item.id() == plain.id()).unwrap();
    assert!(plain_listed.history_refusal().is_none());
    assert_eq!(plain_listed.reviews().len(), 1);
    let native_listed = listing
        .iter()
        .find(|item| item.id() == native.id())
        .unwrap();
    assert!(matches!(
        native_listed.history_refusal().and_then(journal_error),
        Some(JournalError::CorruptConflictIndex { conflict, .. }) if *conflict == native.id()
    ));
    assert_eq!(native_listed.reviews(), []);

    let later_reviewer = human("multi-conflict", "carol");
    bounded
        .acknowledge_conflict(
            plain.id(),
            plain_listed.current().unwrap().revision(),
            &later_reviewer,
        )
        .unwrap()
        .continue_value()
        .expect("conflict acknowledgement completed");
    assert_eq!(
        bounded
            .conflict_details()
            .unwrap()
            .continue_value()
            .expect("conflict details completed")
            .len(),
        2
    );
}

#[test]
fn a_review_write_over_an_unreadable_review_file_names_its_conflict() {
    let workspace = Workspace::new();
    let reviewer = human("multi-conflict", "alice");
    let operations = seeded(&workspace, TrackingLevel::Complete);
    let conflict = operations
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict details completed")
        .remove(0);
    operations
        .acknowledge_conflict(
            conflict.id(),
            conflict.current().unwrap().revision(),
            &reviewer,
        )
        .unwrap()
        .continue_value()
        .expect("conflict acknowledgement completed");
    let acknowledged_size = review_size(&operations, conflict.id());
    operations.end_session().unwrap();
    drop(operations);

    let bounded = open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::builder()
            .project_record_size_bytes(acknowledged_size - 1)
            .build(),
    );
    let listed = bounded
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict details completed")
        .remove(0);
    assert!(matches!(
        listed.history_refusal().and_then(journal_error),
        Some(JournalError::CorruptConflictIndex { conflict: named, .. }) if *named == conflict.id()
    ));
    let failure = bounded
        .acknowledge_conflict(
            conflict.id(),
            listed.current().unwrap().revision(),
            &human("multi-conflict", "bob"),
        )
        .unwrap_err();
    assert!(matches!(
        journal_error(&failure),
        Some(JournalError::CorruptConflictIndex { conflict: named, .. }) if *named == conflict.id()
    ));
}
