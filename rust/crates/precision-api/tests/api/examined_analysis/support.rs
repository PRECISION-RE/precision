use crate::support::{Harness, attested_native_parts as parts, human, survives};
use precision_api::RawCall;
use precision_claims::{Claim, ExaminedAnalysis, FactValue, Membership, ReferenceAssertion};
use precision_contract::precision::annotation::v1 as wire;
use precision_operations::OperationsConfig;

pub(super) const LIST: &str = "/precision.annotation.v1.AnnotationService/ListConflicts";
pub(super) const RESOLVE: &str = "/precision.annotation.v1.AnnotationService/ResolveConflict";

pub(super) fn seeded() -> (Harness, Claim, ExaminedAnalysis) {
    let harness = Harness::with_parts(OperationsConfig::builder().build(), parts());
    let path = harness.directory.root().join("native-review.exe");
    std::fs::write(&path, precision_fixtures::import_thunk_image()).unwrap();
    let who = human("native-api-setup", "alice");
    let operations = harness.api.operations();
    let input = operations
        .load_input(&path, &who)
        .unwrap()
        .continue_value()
        .expect("test operation completed")
        .image()
        .identity();
    let produced = operations
        .produce_native(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("test operation completed");
    let revision = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("test operation completed")
        .revision();
    operations
        .select_native_analysis(input, &[], 4, revision, &who)
        .unwrap()
        .continue_value()
        .expect("test operation completed");
    let scope = &crate::support::status_of(operations).catalog.namespaces[&produced.namespace];
    let claim = scope
        .claims()
        .unwrap()
        .iter()
        .find(|claim| matches!(claim.content().value(), FactValue::CrossReferences { .. }))
        .unwrap()
        .clone();
    let FactValue::CrossReferences { assertion } = claim.content().value() else {
        panic!("native fixture requires an actual decoded reference")
    };
    operations
        .decide_fact(
            claim.content().element(),
            FactValue::CrossReferences {
                assertion: ReferenceAssertion::builder()
                    .reference(assertion.reference())
                    .membership(Membership::Excluded)
                    .build(),
            },
            &who,
        )
        .unwrap()
        .continue_value()
        .expect("test operation completed");
    let current = operations
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("test operation completed")
        .into_iter()
        .find(|details| {
            details
                .current()
                .is_some_and(|current| current.evidence().claims().contains(&claim))
        })
        .unwrap();
    let examined = current
        .current()
        .unwrap()
        .evidence()
        .analysis()
        .unwrap()
        .clone();
    assert_ne!(examined.namespaces, []);
    assert!(
        examined
            .namespaces
            .iter()
            .all(|held| held.inline().is_none())
    );
    (harness, claim, examined)
}

pub(super) async fn list(harness: &Harness) -> wire::ListConflictsResponse {
    let who = human("native-api-reader", "reader");
    let binary = harness
        .annotation(&who)
        .list_conflicts(wire::ListConflictsRequest::default())
        .await
        .unwrap()
        .into_owned();
    let json = RawCall::send(&harness.transport, &who, LIST, "{}")
        .await
        .unwrap();
    let json: wire::ListConflictsResponse = serde_json::from_str(&json).unwrap();
    assert_eq!(binary, json);
    survives(&binary);
    binary
}

fn stamp(original: precision_journal::AnalysisRevision, projected: &wire::AnalysisRevision) {
    assert_eq!(projected.canonical, original.canonical.get());
    assert_eq!(projected.derived, original.derived.get());
    assert_eq!(projected.incarnation, original.incarnation.to_string());
    assert_eq!(projected.view, original.view.to_string());
}

/// Each entry crosses the wire as a reference: its semantic namespace, its view and its evidence address.
///
/// The content behind the address is fetched through the evidence read; no inline content is carried.
pub(super) fn check(original: &ExaminedAnalysis, projected: &wire::ExaminedAnalysis) {
    stamp(original.revision, projected.revision.as_option().unwrap());
    assert_eq!(original.namespaces.len(), projected.namespaces.len());
    for (entry, held) in original.namespaces.iter().zip(&projected.namespaces) {
        let precision_claims::ExaminedNamespaceEntry::Referenced(reference) = entry else {
            panic!("the captured evidence holds references");
        };
        assert_eq!(
            held.namespace_id,
            reference.namespace.identity().to_string()
        );
        stamp(
            reference.read_revision,
            held.read_revision.as_option().unwrap(),
        );
        assert_eq!(
            held.evidence_address,
            reference.address.identity().to_string()
        );
        assert_eq!(held.reads.len(), 0);
        assert_eq!(held.references.len(), 0);
    }
}
