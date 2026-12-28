//! A review of a native conflict whose read certificate cannot fit into one project record.

use super::super::support::{counting_parts, open};
use super::review_provenance::{exercise_review, republish_with_reads, seeded_qualified_conflict};
use crate::conflict_support::{journal_error, seeded};
use crate::support::{Workspace, human};
use precision_attribution::TrackingLevel;
use precision_binary_model::{FileOffset, StageAddress};
use precision_claims::{Element, FactKey, FactKind, ReadSelector};
use precision_journal::JournalError;
use precision_resource_bounds::{ResourceBound, ResourceBounds};
use std::sync::{Arc, atomic::AtomicUsize};

/// Distinct file offsets for a certificate larger than the default project record.
const FILE_READS: u64 = 8 * 1024;

/// Enough for the small review, below one block of the native evidence.
const SMALL_RECORD_BYTES: u64 = 8 * 1024;

#[test]
fn one_large_native_certificate_survives_review_resolution_restart_and_history() {
    let workspace = Workspace::new();
    let plain = seeded(&workspace, TrackingLevel::Complete);
    let peer = plain
        .conflict_details()
        .unwrap()
        .continue_value()
        .unwrap()
        .remove(0)
        .id();
    plain.end_session().unwrap();
    drop(plain);
    let (operations, namespace, original, details) = seeded_qualified_conflict(&workspace);
    let input = original.content().element().input().unwrap();
    let journal = operations.project().journal();
    let snapshot = journal
        .complete_analysis_status_for_tests()
        .unwrap()
        .continue_value()
        .unwrap()
        .arbitration;
    republish_with_reads(
        &operations,
        &snapshot,
        namespace,
        (0..FILE_READS).map(|offset| ReadSelector::Fact {
            fact: FactKey::builder()
                .element(Element::new(
                    input,
                    StageAddress::FileImage(FileOffset::new(offset)),
                ))
                .kind(FactKind::NoReturn)
                .build(),
        }),
    );
    drop(snapshot);
    let status = crate::support::complete_status(&operations).unwrap();
    let reads = status.catalog.namespaces[&namespace].reads().unwrap();
    let encoded = precision_project_format::encode_record(reads).unwrap();
    assert!(
        u64::try_from(encoded.len()).unwrap()
            > operations.bounds().limit(ResourceBound::ProjectRecordSize)
    );
    operations.end_session().unwrap();
    drop(operations);

    let limited = open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::builder()
            .project_record_size_bytes(SMALL_RECORD_BYTES)
            .build(),
    );
    let listing = limited
        .conflict_details()
        .unwrap()
        .continue_value()
        .unwrap();
    let native = listing
        .iter()
        .find(|item| item.id() == details.id())
        .unwrap();
    let small = listing.iter().find(|item| item.id() == peer).unwrap();
    let reviewer = human("native-review-test", "alice");
    let sequence = limited.project().journal().last_sequence().unwrap();
    let refusal = limited
        .acknowledge_conflict(
            details.id(),
            native.current().unwrap().revision(),
            &reviewer,
        )
        .unwrap_err();
    assert!(
        matches!(journal_error(&refusal), Some(JournalError::EvidenceFile(_))),
        "{refusal:?}"
    );
    assert_eq!(
        limited.project().journal().last_sequence().unwrap(),
        sequence
    );
    limited
        .acknowledge_conflict(peer, small.current().unwrap().revision(), &reviewer)
        .unwrap()
        .continue_value()
        .expect("only the chosen peer's records should be admitted");
    limited.end_session().unwrap();
    drop(limited);

    let operations = open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    let current = operations
        .conflict_details()
        .unwrap()
        .continue_value()
        .unwrap()
        .into_iter()
        .find(|item| item.id() == details.id())
        .unwrap();
    exercise_review(&workspace, operations, namespace, &original, &current);
}
