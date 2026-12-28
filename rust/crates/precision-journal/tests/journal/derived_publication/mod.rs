//! Atomic native publication, complete read admission and coherent recovery.

mod baseline_unavailable;
mod bounded_open;
mod canonical_read_set;
mod catalogue_admission;
mod catalogue_atomicity;
mod codec_stack;
mod confirmed_editions;
mod counting_store;
mod drift;
mod drift_confirmation;
mod drift_under_bound;
mod duplicate_namespaces;
mod element_index;
mod evidence_memo;
mod evidence_pages;
mod family_generations;
mod family_isolation;
mod header_validation;
mod held_graph;
mod held_target;
mod isolation_reread;
mod lazy_reads;
mod listing_pages;
mod lowered_entry_count;
mod measurements;
mod namespace_bytes;
mod namespace_routes;
mod oversized_rows;
mod purge;
mod record_bound;
mod resource_attestation;
mod retention_bound;
mod row_encodings;
mod row_integrity;
mod row_writes;
mod selected_recipes;
mod selection_witness;
mod semantic_namespace;
mod snapshot_read_set;
mod store_layout_lift;
mod support;
mod tampering_store;
mod two_packages;
mod unverified_header;
mod validation_refusals;
mod view_admission;

use crate::common::native_publication::{native_fixture, native_fixture_with_returns};
use crate::common::status_evidence;
use crate::common::{Project, assert_request, manifest_bytes, name_claim};
use precision_claims::{ReadSelector, SourceClass};
use precision_journal::{
    CacheWriteOutcome, DerivedOutputError, NamespaceState, PublicationOutcome,
};
#[cfg(feature = "fault-injection")]
use precision_journal::{JournalError, PendingCause};
use support::{native_selectors, select_request, source_element};

#[test]
fn a_reopened_catalog_preserves_its_actual_incarnation_and_revision() {
    let project = Project::new();
    let before = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete")
        .revision();
    let project = project.reopened();
    assert_eq!(
        project
            .journal
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("snapshot must complete")
            .revision(),
        before
    );
}

#[test]
fn empty_native_success_is_atomic_idempotent_and_outside_canonical_history() {
    let project = Project::new();
    let fixture = native_fixture(&[0xc3]);
    project
        .journal
        .append(&select_request(&fixture.recipe))
        .unwrap()
        .continue_value()
        .expect("selection must complete");
    let before = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let canonical = manifest_bytes(&project).unwrap();
    let events = project.journal.subscribe();
    let capability = project
        .journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let selectors = [ReadSelector::Policy, ReadSelector::Selection];
    let reads = fixture.certificate(&before, &selectors).unwrap();
    let expected_reads = precision_claims::ReadCertificate::new(reads.observations().to_vec());
    let outcome = project
        .journal
        .publish_namespace_fixture(
            &capability,
            before.revision(),
            Vec::new(),
            reads,
            fixture.qualification.clone(),
            &precision_journal::PublicationResources::builder()
                .producer(&fixture.run)
                .build(),
        )
        .unwrap();
    let std::ops::ControlFlow::Continue(PublicationOutcome::Stored { revision }) = outcome else {
        panic!("empty complete publication was not stored")
    };
    assert_eq!(revision.canonical, before.sequence());
    assert_eq!(revision.derived, before.revision().derived.next().unwrap());
    assert_eq!(manifest_bytes(&project).unwrap(), canonical);
    assert!(matches!(
        events.try_recv(),
        Err(std::sync::mpsc::TryRecvError::Empty)
    ));
    let after = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let namespace = fixture.recipe.namespace().unwrap();
    assert_eq!(
        status_evidence(&project.journal).namespaces[&namespace].claim_rows,
        0
    );
    assert_eq!(
        after.namespace_reads(namespace).unwrap(),
        std::ops::ControlFlow::Continue(Some(expected_reads))
    );
    assert_eq!(
        after.namespace_state(namespace),
        Some(&NamespaceState::Current)
    );
    assert_eq!(
        project
            .journal
            .publish_namespace_fixture(
                &capability,
                after.revision(),
                Vec::new(),
                fixture.certificate(&before, &selectors).unwrap(),
                fixture.qualification,
                &precision_journal::PublicationResources::builder()
                    .producer(&fixture.run)
                    .build(),
            )
            .unwrap(),
        std::ops::ControlFlow::Continue(PublicationOutcome::Unchanged { revision })
    );
    assert_reopened_selection(&project.reopened(), revision);
}

fn assert_reopened_selection(project: &Project, revision: precision_journal::AnalysisRevision) {
    assert_eq!(
        project
            .journal
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("snapshot must complete")
            .revision(),
        revision
    );
    assert_eq!(
        project
            .journal
            .manifest()
            .unwrap()
            .selected_analysis()
            .len(),
        1
    );
}

#[test]
fn qualified_native_claims_enter_the_selected_coherent_view_and_stale_tokens_refuse() {
    let project = Project::new();
    let fixture = native_fixture(&[0xa1, 0x20, 0x10, 0x40, 0, 0xc3]);
    assert_eq!(
        precision_binary_model::InputIdentity::of_content(&fixture.bytes),
        fixture.recipe.request.input
    );
    assert_eq!(fixture.claims.len(), 1);
    project
        .journal
        .append(&select_request(&fixture.recipe))
        .unwrap()
        .continue_value()
        .expect("selection must complete");
    let before = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let witness = precision_binary_model::InputIdentity::of_content(b"no-return-witness");
    let key = before.cache_key(fixture.recipe.identity.clone(), witness);
    assert_eq!(
        project
            .journal
            .cache_result(&key, b"before publication")
            .unwrap(),
        std::ops::ControlFlow::Continue(CacheWriteOutcome::Stored)
    );
    let capability = project
        .journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let reads = fixture.certificate(&before, &[]).unwrap();
    assert!(matches!(
        project
            .journal
            .publish_namespace_fixture(
                &capability,
                before.revision(),
                fixture.claims.clone(),
                reads,
                fixture.qualification.clone(),
                &precision_journal::PublicationResources::builder()
                    .producer(&fixture.run)
                    .build(),
            )
            .unwrap(),
        std::ops::ControlFlow::Continue(PublicationOutcome::Stored { .. })
    ));
    let after = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    assert_eq!(after.sequence(), before.sequence());
    assert_eq!(after.current_claims(), fixture.claims);
    assert_eq!(after.resolution().facts().len(), 1);
    assert_eq!(
        project
            .journal
            .entity(source_element(&fixture))
            .unwrap()
            .claims(),
        []
    );
    assert_eq!(
        project.journal.cached_result(&key).unwrap(),
        std::ops::ControlFlow::Continue(Some(b"before publication".to_vec()))
    );
    assert_eq!(
        project
            .journal
            .cache_result(&key, b"after publication")
            .unwrap(),
        std::ops::ControlFlow::Continue(CacheWriteOutcome::Stored)
    );
    assert_eq!(
        project
            .journal
            .publish_namespace_fixture(
                &capability,
                before.revision(),
                fixture.claims.clone(),
                fixture.certificate(&before, &[]).unwrap(),
                fixture.qualification,
                &precision_journal::PublicationResources::builder()
                    .producer(&fixture.run)
                    .build(),
            )
            .unwrap(),
        std::ops::ControlFlow::Continue(PublicationOutcome::Stale {
            revision: after.revision()
        })
    );
}

#[test]
fn a_successful_output_empty_pass_cannot_omit_its_actual_unmapped_return_read() {
    let project = Project::new();
    let fixture = native_fixture(&[0xe8, 0, 0x10, 0, 0, 0xc3]);
    assert_eq!(fixture.claims, []);
    assert_eq!(fixture.qualification.return_queries().len(), 1);
    let before = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let capability = project
        .journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let empty = fixture.certificate(&before, &[]).unwrap();
    let failure = project
        .journal
        .publish_namespace_fixture(
            &capability,
            before.revision(),
            Vec::new(),
            empty,
            fixture.qualification.clone(),
            &precision_journal::PublicationResources::builder()
                .producer(&fixture.run)
                .build(),
        )
        .unwrap_err();
    let native = support::native_output_error(&failure);
    assert!(
        matches!(native, DerivedOutputError::MissingNativeRead { selector }
        if selector == fixture.qualification.return_queries()[0].selector())
    );
    assert_eq!(
        project
            .journal
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("snapshot must complete")
            .revision(),
        before.revision()
    );
    let complete = fixture
        .certificate(&before, &native_selectors(&fixture.qualification))
        .unwrap();
    assert!(matches!(
        project
            .journal
            .publish_namespace_fixture(
                &capability,
                before.revision(),
                Vec::new(),
                complete,
                fixture.qualification,
                &precision_journal::PublicationResources::builder()
                    .producer(&fixture.run)
                    .build(),
            )
            .unwrap(),
        std::ops::ControlFlow::Continue(PublicationOutcome::Stored { .. })
    ));
}

#[test]
fn native_continuation_decisions_must_match_the_complete_current_read() {
    use precision_binary_model::VirtualAddress;
    use std::collections::BTreeSet;

    let project = Project::new();
    let code = support::call_then_memory_code();
    let offered = BTreeSet::from([VirtualAddress::new(
        precision_fixtures::SMALL_IMAGE_TEXT_ADDRESS + 0x20,
    )]);
    let fixture = native_fixture_with_returns(&code, &offered);
    assert!(
        !fixture
            .qualification
            .references()
            .iter()
            .any(|reference| { reference.kind() == precision_claims::CrossReferenceKind::Data })
    );
    let before = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let capability = project
        .journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let reads = fixture
        .certificate(&before, &native_selectors(&fixture.qualification))
        .unwrap();
    let failure = project.journal.publish_namespace_fixture(
        &capability,
        before.revision(),
        fixture.claims,
        reads,
        fixture.qualification,
        &precision_journal::PublicationResources::builder()
            .producer(&fixture.run)
            .build(),
    );
    let failure = failure.unwrap_err();
    let native = support::native_output_error(&failure);
    assert!(matches!(
        native,
        DerivedOutputError::NativeContinuation {
            expected_suppressed: false,
            actual_suppressed: true,
            ..
        }
    ));
    assert_eq!(
        project
            .journal
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("snapshot must complete")
            .revision(),
        before.revision()
    );
    let actual = native_fixture(&code);
    assert!(
        actual
            .qualification
            .references()
            .iter()
            .any(|reference| { reference.kind() == precision_claims::CrossReferenceKind::Data })
    );
    let reads = actual
        .certificate(&before, &native_selectors(&actual.qualification))
        .unwrap();
    assert!(matches!(
        project
            .journal
            .publish_namespace_fixture(
                &capability,
                before.revision(),
                actual.claims,
                reads,
                actual.qualification,
                &precision_journal::PublicationResources::builder()
                    .producer(&actual.run)
                    .build(),
            )
            .unwrap(),
        std::ops::ControlFlow::Continue(PublicationOutcome::Stored { .. })
    ));
}

#[test]
fn resolved_return_properties_admit_only_the_consulted_matching_decision() {
    use crate::common::person;
    use precision_binary_model::VirtualAddress;
    use precision_claims::{Claim, ClaimContent, EvidenceClass, FactValue, ReturnBehavior};
    use std::collections::BTreeSet;

    for behavior in [ReturnBehavior::Returns, ReturnBehavior::DoesNotReturn] {
        let project = Project::new();
        let code = support::call_then_memory_code();
        let expected_suppressed = behavior == ReturnBehavior::DoesNotReturn;
        let target = VirtualAddress::new(precision_fixtures::SMALL_IMAGE_TEXT_ADDRESS + 0x20);
        let opposite = if expected_suppressed {
            BTreeSet::new()
        } else {
            BTreeSet::from([target])
        };
        let wrong = native_fixture_with_returns(&code, &opposite);
        project
            .journal
            .append(&select_request(&wrong.recipe))
            .unwrap()
            .continue_value()
            .expect("selection must complete");
        let ReadSelector::Fact { fact } = wrong.qualification.return_queries()[0].selector() else {
            panic!("fixture target has a mapped return slot")
        };
        let claim = Claim::new(
            ClaimContent::builder()
                .bounds(project.journal.bounds())
                .element(fact.element())
                .value(FactValue::NoReturn { behavior })
                .source(SourceClass::HumanDecision)
                .producer(wrong.recipe.request.producer.clone())
                .attribution(person())
                .evidence(EvidenceClass::Exact)
                .build()
                .unwrap(),
        );
        project
            .journal
            .append(&assert_request(&[claim]))
            .unwrap()
            .continue_value()
            .expect("append must complete");
        let before = project
            .journal
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("snapshot must complete");
        assert_eq!(
            before
                .resolution()
                .fact(fact)
                .unwrap()
                .value()
                .proves_no_return(),
            expected_suppressed
        );
        let capability = project
            .journal
            .register_native_producer(wrong.recipe.clone())
            .unwrap();
        let failure = support::publish_native(&project, &capability, &before, wrong).unwrap_err();
        let native = support::native_output_error(&failure);
        assert!(matches!(native, DerivedOutputError::NativeContinuation {
            expected_suppressed: expected, actual_suppressed: actual, ..
        } if *expected == expected_suppressed && *actual != expected_suppressed));
        assert_eq!(
            project
                .journal
                .arbitration_snapshot()
                .unwrap()
                .continue_value()
                .expect("snapshot must complete")
                .revision(),
            before.revision()
        );
        let known = if expected_suppressed {
            BTreeSet::from([target])
        } else {
            BTreeSet::new()
        };
        let correct = native_fixture_with_returns(&code, &known);
        assert!(matches!(
            support::publish_native(&project, &capability, &before, correct).unwrap(),
            PublicationOutcome::Stored { .. }
        ));
    }
}

#[cfg(feature = "fault-injection")]
#[test]
fn all_derived_mutations_refuse_a_pending_prefix_and_resume_after_recovery() {
    let mut project = Project::new();
    let fixture = native_fixture(&[0xc3]);
    let capability = project
        .journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let hook = std::sync::Arc::new(precision_cut_points::CutAt::new(
        precision_journal::constants::JOURNAL_COMMITTED_BEFORE_MATERIALIZATION,
    ));
    project.journal = project.journal.with_cut_hook(hook);
    assert!(matches!(
        project.journal.append(&assert_request(&[name_claim(
            0x1000,
            "pending",
            SourceClass::HumanDecision
        )])),
        Err(JournalError::Cut(_))
    ));
    let current = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let reads = fixture.certificate(&current, &[]).unwrap();
    let failures = [
        project
            .journal
            .publish_namespace_fixture(
                &capability,
                current.revision(),
                Vec::new(),
                reads,
                fixture.qualification,
                &precision_journal::PublicationResources::builder()
                    .producer(&fixture.run)
                    .build(),
            )
            .unwrap_err(),
        project
            .journal
            .producer_pending(&capability, current.revision(), PendingCause::Invoking)
            .unwrap_err(),
        project
            .journal
            .require_selected_reconstruction(
                &std::collections::BTreeSet::new(),
                current.revision(),
                &fixture.context,
            )
            .unwrap_err(),
        project
            .journal
            .cache_result(
                &current.cache_key(
                    fixture.recipe.identity,
                    precision_binary_model::InputIdentity::of_content(b"no-return-witness"),
                ),
                b"pending",
            )
            .unwrap_err(),
    ];
    for failure in failures {
        assert!(
            matches!(failure, JournalError::NotMaterialized { sequence } if sequence == precision_journal::Sequence::new(1))
        );
    }
    let project = project.reopened();
    assert_eq!(
        project.journal.materialized_through().unwrap(),
        precision_journal::Sequence::NONE
    );
    assert!(project.recover().unwrap().is_continue());
    let current = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete")
        .revision();
    assert!(matches!(
        project
            .journal
            .producer_pending(&capability, current, PendingCause::Invoking)
            .unwrap(),
        std::ops::ControlFlow::Continue(PublicationOutcome::Stored { .. })
    ));
}

#[test]
fn unattested_reproducible_claims_remain_inspectable_without_becoming_current_support() {
    let project = Project::new();
    let original = [
        name_claim(
            0x1000,
            "unqualified heuristic",
            SourceClass::AnalysisHeuristic,
        ),
        name_claim(
            0x1000,
            "unqualified byte proof",
            SourceClass::BinaryDerivedProof,
        ),
    ];
    project
        .journal
        .append(&assert_request(&original))
        .unwrap()
        .continue_value()
        .expect("append must complete");
    let snapshot = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    assert_eq!(
        snapshot
            .retained_claims()
            .unwrap()
            .continue_value()
            .expect("claim read must complete")
            .len(),
        2
    );
    assert_eq!(snapshot.entities()[0].claims(), original);
    assert_eq!(snapshot.current_claims(), []);
    assert_eq!(snapshot.resolution().facts(), []);
    let imported = name_claim(
        0x1000,
        "retained debug evidence",
        SourceClass::DebugInformation,
    );
    project
        .journal
        .append(&assert_request(std::slice::from_ref(&imported)))
        .unwrap()
        .continue_value()
        .expect("append must complete");
    let snapshot = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    assert_eq!(
        snapshot
            .retained_claims()
            .unwrap()
            .continue_value()
            .expect("claim read must complete")
            .len(),
        3
    );
    assert_eq!(snapshot.current_claims(), [imported]);
}
