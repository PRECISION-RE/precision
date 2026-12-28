//! A confirmation moves a drifted output to current support in one append; a repeat changes nothing.

use std::collections::BTreeSet;

use precision_attribution::TrackingLevel;
use precision_binary_model::VirtualAddress;
use precision_claims::{NamespaceId, NativeQualificationRefusal};
use precision_journal::{
    AppendOutcome, AppendRequest, DerivedError, Journal, JournalError, NamespaceState,
    PublicationResources,
};
use precision_project_format::{ManifestMerge, ProjectManifest};
use precision_resource_bounds::ResourceBounds;
use precision_store_redb::RedbStore;

use super::support::{call_then_memory_code, native_selectors, select_request};
use crate::common::native_publication::native_fixture_with_returns;
use crate::common::{Project, attribution, person};

/// Publishes the native fixture of `code`, with one unproven-root refusal added when `drifted` is set.
fn publish(journal: &Journal<RedbStore>, code: &[u8], drifted: bool) -> NamespaceId {
    let mut fixture = native_fixture_with_returns(code, &BTreeSet::new());
    if drifted {
        fixture
            .qualification
            .refusals
            .push(NativeQualificationRefusal::UnprovenRoot {
                address: VirtualAddress::new(precision_fixtures::SMALL_IMAGE_TEXT_ADDRESS + 0x20),
            });
    }
    let namespace = fixture.recipe.namespace().unwrap();
    let capability = journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let snapshot = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    let reads = fixture
        .certificate(&snapshot, &native_selectors(&fixture.qualification))
        .unwrap();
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
        .unwrap()
        .continue_value()
        .expect("publication completed");
    namespace
}

fn selected_drift(journal: &Journal<RedbStore>) -> NamespaceId {
    let code = call_then_memory_code();
    let namespace = publish(journal, &code, false);
    let recipe = native_fixture_with_returns(&code, &BTreeSet::new()).recipe;
    journal
        .append(&select_request(&recipe))
        .unwrap()
        .continue_value()
        .expect("selection completed");
    assert_eq!(publish(journal, &code, true), namespace);
    namespace
}

#[test]
fn a_drifted_selected_namespace_is_confirmed_current_and_a_repeat_changes_nothing() {
    let project = Project::new();
    let journal = &project.journal;
    let namespace = selected_drift(journal);
    let confirmation = AppendRequest::builder()
        .attribution(person())
        .edits(Vec::new())
        .drift_confirmations(vec![namespace])
        .build();
    journal
        .append(&confirmation)
        .unwrap()
        .continue_value()
        .expect("confirmation completed");
    let snapshot = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    assert_eq!(
        snapshot.namespace_state(namespace),
        Some(&NamespaceState::Current),
        "a confirmed drift must return the namespace to current support"
    );
    assert!(matches!(
        journal
            .append(&confirmation)
            .unwrap()
            .continue_value()
            .expect("confirmation completed"),
        AppendOutcome::Unchanged
    ));
}

fn confirmed_manifest(author: &str) -> (ProjectManifest, ProjectManifest) {
    let project = Project::new();
    let journal = &project.journal;
    let namespace = selected_drift(journal);
    let snapshot = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .unwrap();
    let base = snapshot.manifest().clone();
    drop(snapshot);
    let who = attribution(TrackingLevel::Complete, "cli", author);
    let request = AppendRequest::builder()
        .attribution(who.clone())
        .edits(Vec::new())
        .drift_confirmations(vec![namespace])
        .build();
    journal.append(&request).unwrap().continue_value().unwrap();
    let reopened = project.reopened();
    let confirmed = reopened
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .unwrap();
    assert_eq!(
        confirmed.namespace_state(namespace),
        Some(&NamespaceState::Current)
    );
    let manifest = confirmed.manifest();
    assert_eq!(manifest.selected_analysis().len(), 1);
    assert_eq!(manifest.selected_analysis()[0].selected_by, who);
    (base, manifest.clone())
}

#[test]
fn two_confirmations_of_one_drift_merge_to_a_single_attributed_selection_in_both_orders() {
    let (base, first) = confirmed_manifest("alice");
    let (other_base, second) = confirmed_manifest("bob");
    assert_eq!(base, other_base);
    assert_ne!(first, second);
    let merge = |ours, theirs| {
        let result =
            ManifestMerge::merge(Some(&base), ours, theirs, &ResourceBounds::default()).unwrap();
        assert_eq!(result.conflicts(), []);
        result.merged().clone()
    };
    let merged = merge(&first, &second);
    assert_eq!(merged, merge(&second, &first));
    assert_eq!(merged.selected_analysis().len(), 1);
    assert!(merged == first || merged == second);
    assert_ne!(merged, base);
}

#[test]
fn a_confirmation_of_an_absent_namespace_is_refused_naming_its_state() {
    let project = Project::new();
    let journal = &project.journal;
    let absent = native_fixture_with_returns(&[0x90, 0x90, 0xc3], &BTreeSet::new())
        .recipe
        .namespace()
        .unwrap();
    let refused = journal
        .append(
            &AppendRequest::builder()
                .attribution(person())
                .edits(Vec::new())
                .drift_confirmations(vec![absent])
                .build(),
        )
        .unwrap_err();
    assert!(
        matches!(
            &refused,
            JournalError::Derived(DerivedError::NotPendingDrift { namespace, state })
                if *namespace == absent && state == "absent"
        ),
        "a confirmation of an absent namespace must be refused with its state named: {refused:?}"
    );
}
