//! A publication whose inputs changed sets a new baseline; an unchanged-input publication keeps the confirmed output.

use std::collections::BTreeSet;

use precision_binary_model::VirtualAddress;
use precision_claims::{Claim, NamespaceId, NativeQualificationRefusal, ReadSelector};
use precision_journal::{Journal, NamespaceState, PendingCause, PublicationResources};
use precision_static_analysis::NativeQualification;
use precision_store_redb::RedbStore;

use super::support::{call_then_memory_code, native_selectors};
use crate::common::Project;
use crate::common::native_publication::{NativeFixture, native_fixture_with_returns};

/// Publishes the native fixture of `code` with the claims `shape` chooses and the reads of its qualification
/// plus `extra`, and returns its namespace.
fn publish_shaped(
    journal: &Journal<RedbStore>,
    code: &[u8],
    extra: &[ReadSelector],
    shape: impl FnOnce(Vec<Claim>) -> Vec<Claim>,
    qualify: impl FnOnce(NativeQualification) -> NativeQualification,
) -> NamespaceId {
    let fixture: NativeFixture = native_fixture_with_returns(code, &BTreeSet::new());
    let namespace = fixture.recipe.namespace().unwrap();
    let capability = journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let snapshot = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    let mut selectors = native_selectors(&fixture.qualification);
    selectors.extend_from_slice(extra);
    let reads = fixture.certificate(&snapshot, &selectors).unwrap();
    journal
        .publish_namespace_fixture(
            &capability,
            snapshot.revision(),
            shape(fixture.claims),
            reads,
            qualify(fixture.qualification),
            &PublicationResources::builder()
                .producer(&fixture.run)
                .build(),
        )
        .unwrap()
        .continue_value()
        .expect("publication completed");
    namespace
}

#[test]
fn a_publication_with_the_confirmed_output_stays_current() {
    let project = Project::new();
    let journal = &project.journal;
    let namespace = publish_shaped(
        journal,
        &call_then_memory_code(),
        &[],
        |claims| claims,
        |qualification| qualification,
    );
    let repeated = publish_shaped(
        journal,
        &call_then_memory_code(),
        &[],
        |claims| claims,
        |qualification| qualification,
    );
    assert_eq!(repeated, namespace);
    let snapshot = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    assert_eq!(
        snapshot.namespace_state(namespace),
        Some(&NamespaceState::Current),
        "an output equal to the confirmed output must keep the namespace current"
    );
}

#[test]
fn a_publication_after_its_inputs_changed_is_a_new_baseline_and_stays_current() {
    let project = Project::new();
    let journal = &project.journal;
    let namespace = publish_shaped(
        journal,
        &call_then_memory_code(),
        &[],
        |claims| claims,
        |qualification| qualification,
    );
    let changed = publish_shaped(
        journal,
        &call_then_memory_code(),
        &[ReadSelector::Policy],
        |claims| claims,
        |qualification| qualification,
    );
    assert_eq!(changed, namespace);
    let snapshot = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    assert_eq!(
        snapshot.namespace_state(namespace),
        Some(&NamespaceState::Current),
        "a publication under changed inputs is the new baseline, not drift"
    );
}

#[test]
fn a_refusal_only_change_under_unchanged_inputs_is_pending_drift() {
    let project = Project::new();
    let journal = &project.journal;
    let namespace = publish_shaped(
        journal,
        &call_then_memory_code(),
        &[],
        |claims| claims,
        |qualification| qualification,
    );
    let changed = publish_shaped(
        journal,
        &call_then_memory_code(),
        &[],
        |claims| claims,
        |mut qualification| {
            qualification
                .refusals
                .push(NativeQualificationRefusal::UnprovenRoot {
                    address: VirtualAddress::new(
                        precision_fixtures::SMALL_IMAGE_TEXT_ADDRESS + 0x20,
                    ),
                });
            qualification
        },
    );
    assert_eq!(
        changed, namespace,
        "the two outputs must share one namespace, or the drift assertion is about another namespace"
    );
    let snapshot = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    assert!(
        matches!(
            snapshot.namespace_state(namespace),
            Some(NamespaceState::Pending {
                cause: PendingCause::Drift { confirmed, observed }
            }) if confirmed != observed
        ),
        "a refusal-only change under unchanged inputs must be pending drift"
    );
}
