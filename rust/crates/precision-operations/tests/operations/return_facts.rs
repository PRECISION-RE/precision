//! Effective return properties change analysis without accepting generated candidates.

use crate::support::{TestOperations, Workspace, human};
use precision_attribution::TrackingLevel;
use precision_binary_model::{FileOffset, InputIdentity, StageAddress, VirtualAddress};
use precision_claims::{
    Claim, ClaimContent, ClaimStatus, Element, EvidenceClass, FactKind, FactValue, OverrideTarget,
    Producer, ProducerName, ProducerVersion, ReturnBehavior, SourceActivation, SourceClass,
    SourceSelector,
};
use precision_fixtures::{SMALL_IMAGE_TEXT_ADDRESS, import_thunk_image};
use precision_journal::{ClaimEdit, EntityEdit};
use precision_static_analysis::{EdgeKind, StaticAnalysis};

fn loaded() -> (Workspace, TestOperations, InputIdentity) {
    let workspace = Workspace::new();
    let operations = workspace.operations();
    let bytes = import_thunk_image();
    let path = workspace.root().join("return-facts.exe");
    std::fs::write(&path, &bytes).unwrap();
    let input = InputIdentity::of_content(&bytes);
    operations
        .load_input(&path, &human("cli", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading completed");
    (workspace, operations, input)
}

fn target(input: InputIdentity) -> Element {
    Element::new(input, StageAddress::FileImage(FileOffset::new(0x210)))
}

fn value(behavior: ReturnBehavior) -> FactValue {
    FactValue::NoReturn { behavior }
}

fn analyze(operations: &TestOperations, input: InputIdentity) -> StaticAnalysis {
    let before = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("arbitration snapshot completed");
    let analysis = operations
        .analyze_static(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("static analysis completed");
    let after = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("arbitration snapshot completed");
    assert_eq!(before.sequence(), after.sequence());
    assert_eq!(before.entities(), after.entities());
    assert_eq!(
        analysis.function_property_reads,
        vec![VirtualAddress::new(SMALL_IMAGE_TEXT_ADDRESS + 0x10)]
    );
    analysis
}

fn has_continuation(analysis: &StaticAnalysis) -> bool {
    analysis.references.iter().any(|edge| {
        edge.source == VirtualAddress::new(SMALL_IMAGE_TEXT_ADDRESS)
            && edge.target == Some(VirtualAddress::new(SMALL_IMAGE_TEXT_ADDRESS + 5))
            && edge.kind == EdgeKind::Fallthrough
    })
}

fn append_automatic(
    operations: &TestOperations,
    element: Element,
    source: SourceClass,
    behavior: ReturnBehavior,
) {
    let who = TrackingLevel::Complete.project(&human("analysis-test", "producer"));
    let claim = Claim::new(
        ClaimContent::builder()
            .bounds(&precision_resource_bounds::ResourceBounds::default())
            .element(element)
            .value(value(behavior))
            .source(source)
            .producer(
                Producer::builder()
                    .name(ProducerName::new("test-return-evidence").unwrap())
                    .version(ProducerVersion::new("1").unwrap())
                    .build(),
            )
            .attribution(who.clone())
            .evidence(EvidenceClass::Exact)
            .build()
            .unwrap(),
    );
    operations
        .project()
        .append(
            who,
            vec![EntityEdit::new(element, vec![ClaimEdit::assert(claim)])],
        )
        .unwrap()
        .continue_value()
        .expect("append completed");
}

#[test]
fn human_return_edits_undo_redo_and_restart_restore_the_original_graph() {
    let (workspace, operations, input) = loaded();
    let who = human("cli", "alice");
    let baseline = analyze(&operations, input);
    assert!(has_continuation(&baseline));
    operations
        .decide_fact(target(input), value(ReturnBehavior::DoesNotReturn), &who)
        .unwrap()
        .continue_value()
        .expect("fact decision completed");
    let stopped = analyze(&operations, input);
    assert!(!has_continuation(&stopped));
    assert!(
        stopped
            .references
            .iter()
            .any(|edge| edge.kind == EdgeKind::Call)
    );
    let replacement = operations
        .decide_fact(target(input), value(ReturnBehavior::Returns), &who)
        .unwrap()
        .continue_value()
        .expect("fact decision completed");
    let restored = analyze(&operations, input);
    assert_eq!(format!("{baseline:?}"), format!("{restored:?}"));
    let claims = operations
        .claims(target(input))
        .unwrap()
        .continue_value()
        .expect("claims completed");
    assert_eq!(claims.len(), 2);
    assert_eq!(
        claims
            .iter()
            .filter(|claim| claim.status() == ClaimStatus::Retracted)
            .count(),
        1
    );
    operations
        .undo(Some(replacement.sequence()), &who)
        .unwrap()
        .continue_value()
        .expect("undo completed");
    assert!(!has_continuation(&analyze(&operations, input)));
    operations
        .redo(Some(replacement.sequence()), &who)
        .unwrap()
        .continue_value()
        .expect("redo completed");
    assert_eq!(
        format!("{baseline:?}"),
        format!("{:?}", analyze(&operations, input))
    );
    drop(operations);
    let reopened = workspace.operations();
    assert_eq!(
        format!("{baseline:?}"),
        format!("{:?}", analyze(&reopened, input))
    );
    assert_eq!(
        reopened
            .claims(target(input))
            .unwrap()
            .continue_value()
            .expect("claims completed"),
        claims
    );
}

#[test]
fn unresolved_human_ties_preserve_continuation_and_retraction_restores_the_pin() {
    let (_workspace, operations, input) = loaded();
    let alice = human("cli", "alice");
    let bob = human("cli", "bob");
    operations
        .decide_fact(target(input), value(ReturnBehavior::DoesNotReturn), &alice)
        .unwrap()
        .continue_value()
        .expect("fact decision completed");
    let returning = operations
        .decide_fact(target(input), value(ReturnBehavior::Returns), &bob)
        .unwrap()
        .continue_value()
        .expect("fact decision completed");
    assert!(has_continuation(&analyze(&operations, input)));
    operations
        .retract_claim(target(input), returning.claim().unwrap(), &bob)
        .unwrap()
        .continue_value()
        .expect("retraction completed");
    assert!(!has_continuation(&analyze(&operations, input)));
    assert_eq!(
        operations
            .claims(target(input))
            .unwrap()
            .continue_value()
            .expect("claims completed")
            .len(),
        2
    );
}

#[test]
fn observed_return_refutes_a_debug_non_return_but_preserves_a_human_pin() {
    let (_workspace, operations, input) = loaded();
    append_automatic(
        &operations,
        target(input),
        SourceClass::DebugInformation,
        ReturnBehavior::DoesNotReturn,
    );
    assert!(!has_continuation(&analyze(&operations, input)));
    append_automatic(
        &operations,
        target(input),
        SourceClass::DynamicObservation,
        ReturnBehavior::Returns,
    );
    assert!(has_continuation(&analyze(&operations, input)));
    let who = human("cli", "alice");
    operations
        .decide_fact(target(input), value(ReturnBehavior::DoesNotReturn), &who)
        .unwrap()
        .continue_value()
        .expect("fact decision completed");
    assert!(!has_continuation(&analyze(&operations, input)));
    assert_eq!(
        operations
            .claims(target(input))
            .unwrap()
            .continue_value()
            .expect("claims completed")
            .len(),
        3
    );
}

#[test]
fn unattested_reproducible_return_claims_are_retained_without_current_flow_support() {
    let (_workspace, operations, input) = loaded();
    for (source, behavior) in [
        (
            SourceClass::AnalysisHeuristic,
            ReturnBehavior::DoesNotReturn,
        ),
        (SourceClass::BinaryDerivedProof, ReturnBehavior::Returns),
    ] {
        append_automatic(&operations, target(input), source, behavior);
        assert!(has_continuation(&analyze(&operations, input)));
    }
    assert_eq!(
        operations
            .claims(target(input))
            .unwrap()
            .continue_value()
            .expect("claims completed")
            .len(),
        2
    );
    let snapshot = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("arbitration snapshot completed");
    assert_eq!(snapshot.current_claims(), [] as [Claim; 0]);
    assert_eq!(
        snapshot
            .retained_claims()
            .unwrap()
            .continue_value()
            .expect("retained claims completed")
            .len(),
        2
    );
}

#[test]
fn source_controls_restore_continuation_without_changing_original_assertions() {
    let (_workspace, operations, input) = loaded();
    let who = human("cli", "alice");
    operations
        .decide_fact(target(input), value(ReturnBehavior::DoesNotReturn), &who)
        .unwrap()
        .continue_value()
        .expect("fact decision completed");
    let claims = operations
        .claims(target(input))
        .unwrap()
        .continue_value()
        .expect("claims completed");
    assert!(!has_continuation(&analyze(&operations, input)));
    let selector = SourceSelector::builder()
        .source(SourceClass::HumanDecision)
        .target(OverrideTarget::Kind {
            kind: FactKind::NoReturn,
        })
        .build();
    operations
        .set_source_activation(selector.clone(), SourceActivation::Disabled, &who)
        .unwrap()
        .continue_value()
        .expect("source activation completed");
    assert!(has_continuation(&analyze(&operations, input)));
    operations
        .set_source_activation(selector, SourceActivation::Enabled, &who)
        .unwrap()
        .continue_value()
        .expect("source activation completed");
    assert!(!has_continuation(&analyze(&operations, input)));
    assert_eq!(
        operations
            .claims(target(input))
            .unwrap()
            .continue_value()
            .expect("claims completed"),
        claims
    );
}

#[test]
fn runtime_or_unmapped_file_properties_do_not_reinterpret_file_image_flow() {
    let (_workspace, operations, input) = loaded();
    let who = human("cli", "alice");
    let baseline = analyze(&operations, input);
    for address in [
        StageAddress::RuntimeImage(VirtualAddress::new(SMALL_IMAGE_TEXT_ADDRESS + 0x10)),
        StageAddress::FileImage(FileOffset::new(0xffff)),
    ] {
        operations
            .decide_fact(
                Element::new(input, address),
                value(ReturnBehavior::DoesNotReturn),
                &who,
            )
            .unwrap()
            .continue_value()
            .expect("fact decision completed");
        assert_eq!(
            format!("{baseline:?}"),
            format!("{:?}", analyze(&operations, input))
        );
    }
}

#[test]
fn another_loaded_image_cannot_supply_a_return_property_for_this_input() {
    let (workspace, operations, input) = loaded();
    let mut other = import_thunk_image();
    other[0x220] = 0x90;
    let other_input = InputIdentity::of_content(&other);
    assert_ne!(input, other_input);
    let path = workspace.root().join("other-return-facts.exe");
    std::fs::write(&path, &other).unwrap();
    let who = human("cli", "alice");
    operations
        .load_input(&path, &who)
        .unwrap()
        .continue_value()
        .expect("input loading completed");
    let baseline = analyze(&operations, input);
    operations
        .decide_fact(
            target(other_input),
            value(ReturnBehavior::DoesNotReturn),
            &who,
        )
        .unwrap()
        .continue_value()
        .expect("fact decision completed");
    assert_eq!(
        format!("{baseline:?}"),
        format!("{:?}", analyze(&operations, input))
    );
    assert!(!has_continuation(&analyze(&operations, other_input)));
}
