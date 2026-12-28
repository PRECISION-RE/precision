use super::super::support::{changed_build_parts, open};
use super::support::selected_native;
use crate::support::{Workspace, human};
use precision_claims::SourceClass;
use precision_journal::NamespaceState;
use precision_resource_bounds::ResourceBounds;
use std::sync::{Arc, atomic::AtomicUsize};

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
fn original_derived_claims_remain_inspectable_with_human_claims_across_view_transitions() {
    let workspace = Workspace::new();
    let (operations, input, namespace) = selected_native(&workspace);
    let selected = crate::support::complete_status(&operations).unwrap();
    let original = &selected.catalog.namespaces[&namespace];
    assert_ne!(
        original.claims().unwrap_or_default(),
        [] as [precision_claims::Claim; 0]
    );
    let subject = original.claims().unwrap_or_default()[0].content().element();
    let claims: Vec<_> = original
        .claims()
        .unwrap_or_default()
        .iter()
        .filter(|claim| claim.content().element() == subject)
        .cloned()
        .collect();
    assert_eq!(
        operations
            .claims(subject)
            .unwrap()
            .continue_value()
            .expect("claims completed"),
        claims
    );
    let who = human("retained-query-test", "alice");
    operations
        .deselect_analysis(namespace, selected.revision, &who)
        .unwrap()
        .continue_value()
        .expect("deselection completed");
    assert_eq!(
        operations
            .claims(subject)
            .unwrap()
            .continue_value()
            .expect("claims completed"),
        claims
    );
    assert_eq!(
        operations
            .element_facts(subject)
            .unwrap()
            .continue_value()
            .expect("facts completed"),
        [] as [precision_claims::ResolvedFact; 0]
    );
    let decision = operations
        .rename_function(subject, "examined_function", &who)
        .unwrap()
        .continue_value()
        .expect("rename completed");
    let retained = operations
        .claims(subject)
        .unwrap()
        .continue_value()
        .expect("claims completed");
    assert_eq!(retained.len(), claims.len() + 1);
    let canonical = retained
        .iter()
        .find(|claim| claim.id() == decision.claim().unwrap())
        .unwrap();
    assert_eq!(canonical.content().source(), SourceClass::HumanDecision);
    for claim in &claims {
        assert!(retained.contains(claim));
    }
    let revision = crate::support::complete_status(&operations)
        .unwrap()
        .revision;
    operations
        .select_native_analysis(input, &[], 4, revision, &who)
        .unwrap()
        .continue_value()
        .expect("native selection completed");
    assert_eq!(
        operations
            .claims(subject)
            .unwrap()
            .continue_value()
            .expect("claims completed"),
        retained
    );
    drop(operations);
    let operations = open(
        &workspace,
        changed_build_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    let pending = crate::support::complete_status(&operations).unwrap();
    assert!(matches!(
        pending.catalog.namespaces[&namespace].state().clone(),
        NamespaceState::Pending {
            cause: precision_journal::PendingCause::ReconstructionRequired
        }
    ));
    assert_eq!(
        operations
            .claims(subject)
            .unwrap()
            .continue_value()
            .expect("claims completed"),
        retained
    );
    let current = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("arbitration snapshot completed")
        .current_claims();
    assert_eq!(current, vec![canonical.clone()]);
}
