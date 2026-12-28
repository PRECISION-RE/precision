//! Drift and a lowered retention bound together: a candidate admitted by its own measure that ends pending for drift
//! keeps that cause, the bound never erases it, the confirmed baseline stays inspectable beside the observed output,
//! and the confirmation that follows a raised bound makes the observed output the baseline.

use std::collections::BTreeSet;

use precision_binary_model::VirtualAddress;
use precision_claims::{NamespaceId, NativeQualificationRefusal};
use precision_journal::{
    AppendRequest, Journal, JournalError, NamespaceState, NamespaceSummary, PendingCause,
    PublicationOutcome, PublicationResources,
};
use precision_resource_bounds::ResourceBounds;
use precision_store::Store;

use super::support::{call_then_memory_code, native_selectors, select_request};
use crate::common::native_publication::native_fixture_with_returns;
use crate::common::{Project, person};

/// Publishes the fixture, with one unproven-root refusal added when `drifted` is set.
fn publish<S: Store>(
    journal: &Journal<S>,
    drifted: bool,
) -> Result<PublicationOutcome, JournalError> {
    publish_with_reads(journal, drifted, &[])
}

fn publish_with_reads<S: Store>(
    journal: &Journal<S>,
    drifted: bool,
    additional_reads: &[precision_claims::ReadSelector],
) -> Result<PublicationOutcome, JournalError> {
    let mut fixture = native_fixture_with_returns(&call_then_memory_code(), &BTreeSet::new());
    if drifted {
        fixture
            .qualification
            .refusals
            .push(NativeQualificationRefusal::UnprovenRoot {
                address: VirtualAddress::new(precision_fixtures::SMALL_IMAGE_TEXT_ADDRESS + 0x20),
            });
    }
    let capability = journal.register_native_producer(fixture.recipe.clone())?;
    let snapshot = journal
        .arbitration_snapshot()?
        .continue_value()
        .expect("snapshot completed");
    let mut selectors = native_selectors(&fixture.qualification);
    selectors.extend_from_slice(additional_reads);
    let reads = fixture.certificate(&snapshot, &selectors)?;
    journal
        .publish_namespace_fixture(
            &capability,
            snapshot.revision(),
            fixture.claims,
            reads,
            fixture.qualification,
            &PublicationResources::builder()
                .producer(&fixture.run)
                .build(),
        )
        .map(|outcome| outcome.continue_value().expect("publication completed"))
}

fn namespace() -> NamespaceId {
    native_fixture_with_returns(&call_then_memory_code(), &BTreeSet::new())
        .recipe
        .namespace()
        .unwrap()
}

fn summary(journal: &Journal<impl Store>) -> NamespaceSummary {
    journal
        .namespace_summaries_page(None, None, 16)
        .unwrap()
        .continue_value()
        .expect("summary page completed")
        .items
        .into_iter()
        .find(|summary| summary.namespace == namespace())
        .expect("the namespace has a header")
}

fn selected_and_published() -> Project {
    let project = Project::new();
    publish(&project.journal, false).unwrap();
    project
        .journal
        .append(&select_request(
            &native_fixture_with_returns(&call_then_memory_code(), &BTreeSet::new()).recipe,
        ))
        .unwrap()
        .continue_value()
        .expect("selection completed");
    project
}

/// An entry count that admits the namespace exactly and refuses one entry more.
fn exact_bound(journal: &Journal<impl Store>) -> ResourceBounds {
    let held = summary(journal);
    ResourceBounds::builder()
        .entry_count(held.claim_rows + held.read_rows)
        .build()
}

#[test]
fn a_candidate_admitted_by_its_own_measure_that_ends_pending_for_drift_keeps_that_cause() {
    let project = selected_and_published();
    let bounds = exact_bound(&project.journal);
    let bounded = project.reopened_with_bounds(bounds);

    let outcome = publish(&bounded.journal, true).unwrap();

    assert!(
        matches!(outcome, PublicationOutcome::Excluded { .. }),
        "admitted, then excluded for drift: {outcome:?}"
    );
    assert!(matches!(
        summary(&bounded.journal).state,
        NamespaceState::Pending {
            cause: PendingCause::Drift { .. }
        }
    ));
}

#[test]
fn a_drifted_namespace_above_a_lowered_bound_keeps_drift_and_both_digests_and_confirms_after_a_raise()
 {
    let project = selected_and_published();
    let baseline = summary(&project.journal).content_digest;
    publish(&project.journal, true).unwrap();
    let drifted = summary(&project.journal);
    assert_ne!(drifted.content_digest, baseline);
    assert_eq!(
        drifted.confirmed_content_digest,
        Some(baseline),
        "the baseline is retained"
    );
    let held = drifted.claim_rows + drifted.read_rows;

    let lowered =
        project.reopened_with_bounds(ResourceBounds::builder().entry_count(held - 1).build());
    lowered
        .journal
        .append(
            &AppendRequest::builder()
                .attribution(person())
                .edits(Vec::new())
                .manifest_edits(vec![precision_journal::ManifestEdit::add_input(
                    precision_binary_model::InputIdentity::of_content(b"another input"),
                )])
                .build(),
        )
        .unwrap()
        .continue_value()
        .expect("append completed");
    let kept = summary(&lowered.journal);

    assert!(
        matches!(
            kept.state,
            NamespaceState::Pending {
                cause: PendingCause::Drift { .. }
            }
        ),
        "the bound does not erase drift: {:?}",
        kept.state
    );
    assert_eq!(
        (kept.content_digest, kept.confirmed_content_digest),
        (drifted.content_digest, Some(baseline)),
        "the observed output and the confirmed baseline are both inspectable"
    );

    let raised = lowered.reopened_with_bounds(ResourceBounds::default());
    raised
        .journal
        .append(
            &AppendRequest::builder()
                .attribution(person())
                .edits(Vec::new())
                .drift_confirmations(vec![namespace()])
                .build(),
        )
        .unwrap()
        .continue_value()
        .expect("append completed");
    let confirmed = summary(&raised.journal);
    assert_eq!(confirmed.state, NamespaceState::Current);
    assert_eq!(
        confirmed.confirmed_content_digest,
        Some(confirmed.content_digest),
        "the confirmation makes the observed output the baseline"
    );
}

fn encoded_output(journal: &Journal<impl Store>) -> Vec<Vec<u8>> {
    use precision_journal::EvidenceKind;

    let mut rows = Vec::new();
    let mut after = None;
    loop {
        let page = journal
            .namespace_claims_page(namespace(), None, after, 1)
            .unwrap()
            .continue_value()
            .expect("claims page completed");
        if page.items.is_empty() {
            break;
        }
        for claim in page.items {
            after = Some(claim.id());
            rows.push(precision_project_format::encode_record(&claim).unwrap());
        }
    }
    for kind in [
        EvidenceKind::Read,
        EvidenceKind::Reference,
        EvidenceKind::ReturnRead,
        EvidenceKind::ReturnQuery,
        EvidenceKind::Refusal,
    ] {
        let mut after = None;
        loop {
            let page = journal
                .namespace_rows_page(namespace(), kind, None, after, 1)
                .unwrap()
                .continue_value()
                .expect("evidence page completed");
            if page.items.is_empty() {
                break;
            }
            for (index, row) in page.items {
                after = Some(index);
                rows.push(precision_project_format::encode_record(&row).unwrap());
            }
        }
    }
    rows
}

fn held_baseline() -> (Project, precision_binary_model::InputIdentity, Vec<Vec<u8>>) {
    let project = selected_and_published();
    let baseline = summary(&project.journal).content_digest;
    let original = encoded_output(&project.journal);
    assert_ne!(original, [] as [std::vec::Vec<u8>; 0]);
    let before = summary(&project.journal);
    let lowered = project.reopened_with_bounds(
        ResourceBounds::builder()
            .entry_count(before.claim_rows + before.read_rows - 1)
            .build(),
    );
    lowered
        .journal
        .append(
            &AppendRequest::builder()
                .attribution(person())
                .edits(Vec::new())
                .manifest_edits(vec![precision_journal::ManifestEdit::add_input(
                    precision_binary_model::InputIdentity::of_content(b"another input"),
                )])
                .build(),
        )
        .unwrap()
        .continue_value()
        .expect("append completed");
    let under_hold = summary(&lowered.journal);
    assert!(
        matches!(
            under_hold.state,
            NamespaceState::Pending {
                cause: PendingCause::RetentionBound { .. }
            }
        ),
        "before first: {:?}",
        under_hold.state
    );
    assert_eq!(
        (
            under_hold.content_digest,
            under_hold.confirmed_content_digest
        ),
        (baseline, Some(baseline)),
        "the rows of the baseline are inspectable while it is before"
    );
    assert_eq!(
        encoded_output(&lowered.journal),
        original,
        "original output values remain inspectable while held"
    );

    let raised = lowered.reopened_with_bounds(ResourceBounds::default());
    assert_eq!(
        encoded_output(&raised.journal),
        original,
        "restart and a raised bound preserve original output values"
    );
    (raised, baseline, original)
}

#[test]
fn a_hold_before_the_drifted_candidate_keeps_the_baseline_inspectable_and_the_candidate_drifts() {
    let (raised, baseline, original) = held_baseline();
    let drifted = publish(&raised.journal, true).unwrap();
    let after_drift = summary(&raised.journal);
    assert!(
        matches!(drifted, PublicationOutcome::Excluded { .. }),
        "{drifted:?}"
    );
    assert!(
        matches!(
            after_drift.state,
            NamespaceState::Pending {
                cause: PendingCause::Drift { .. }
            }
        ),
        "the same reads and realisation with another output is drift: {:?}",
        after_drift.state
    );
    assert_eq!(after_drift.confirmed_content_digest, Some(baseline));
    assert_ne!(encoded_output(&raised.journal), original);
}

#[test]
fn changed_reads_after_a_hold_and_restart_establish_a_new_baseline() {
    let (raised, baseline, original) = held_baseline();
    let published = publish_with_reads(
        &raised.journal,
        true,
        &[precision_claims::ReadSelector::Policy],
    )
    .unwrap();
    assert!(matches!(published, PublicationOutcome::Stored { .. }));
    let after = summary(&raised.journal);
    assert_eq!(after.state, NamespaceState::Current);
    assert_ne!(after.content_digest, baseline);
    assert_eq!(after.confirmed_content_digest, Some(after.content_digest));
    assert_ne!(encoded_output(&raised.journal), original);
}
