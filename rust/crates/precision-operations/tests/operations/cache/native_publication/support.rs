use super::super::support::{counting_parts, open_with_clock};
use crate::support::{TestOperations, Workspace, human};
use precision_binary_model::InputIdentity;
use precision_claims::NamespaceId;
use precision_clock::{Clock, SystemClock};
use precision_resource_bounds::ResourceBounds;
use std::sync::{Arc, atomic::AtomicUsize};

pub(super) const MINIMUM_STRING_CHARACTERS: u32 = 4;

pub(super) fn selected_native(
    workspace: &Workspace,
) -> (TestOperations, InputIdentity, NamespaceId) {
    selected_native_with_bounds(workspace, ResourceBounds::default(), Arc::new(SystemClock))
}

pub(super) fn selected_native_with_bounds(
    workspace: &Workspace,
    bounds: ResourceBounds,
    clock: Arc<dyn Clock>,
) -> (TestOperations, InputIdentity, NamespaceId) {
    let operations = open_with_clock(
        workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        bounds,
        clock,
    );
    let (input, namespace) = select_native_fixture(workspace, &operations);
    (operations, input, namespace)
}

pub(super) fn select_native_fixture(
    workspace: &Workspace,
    operations: &TestOperations,
) -> (InputIdentity, NamespaceId) {
    let path = workspace.root().join("reconstructed-native.exe");
    std::fs::write(&path, precision_fixtures::import_thunk_image()).unwrap();
    let input = operations
        .load_input(&path, &human("reconstruction-test", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading must complete")
        .image()
        .identity();
    let produced = operations
        .produce_native(input, &[], MINIMUM_STRING_CHARACTERS)
        .unwrap()
        .continue_value()
        .expect("native production must complete");
    let before = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    operations
        .select_native_analysis(
            input,
            &[],
            MINIMUM_STRING_CHARACTERS,
            before.revision(),
            &human("reconstruction-test", "alice"),
        )
        .unwrap()
        .continue_value()
        .expect("native selection must complete");
    (input, produced.namespace)
}

pub(super) fn retained_publication_run(
    bounds: &ResourceBounds,
    held: &precision_journal::DerivedNamespace,
) -> (
    precision_resource_bounds::ResourceRunOwner,
    precision_pass_host::PassContext,
) {
    use precision_pass_host::{Deadline, PassBudget, PassContext};
    use precision_resource_bounds::{BoundRole, ResourceBound, ResourceRunOwner};

    let mut declarations =
        precision_static_analysis::RecursiveAnalysis::resource_declarations_for(None);
    declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
    declarations.declare(ResourceBound::ProjectRecordSize, BoundRole::Attestation);
    let parent = ResourceRunOwner::builder()
        .bounds(bounds)
        .declarations(&declarations)
        .build();
    let parent_context = PassContext::builder()
        .resources(parent.resources())
        .deadline(Deadline::starting_now(bounds.pass_time_budget()))
        .build();
    let (owner, context) = parent_context
        .producer_scope(bounds, &declarations)
        .unwrap();
    assert_eq!(owner.resources().identity_bounds(), held.recipe.bounds);
    let mut budget = PassBudget::new(&context);
    for claim in &held.claims {
        let encoded = precision_project_format::encode_identity(claim).unwrap();
        context
            .resources()
            .check(ResourceBound::ProjectRecordSize, encoded.len() as u64)
            .unwrap();
        budget
            .charge::<precision_claims::Claim>(encoded.len())
            .unwrap();
    }
    budget.checkpoint().unwrap();
    owner.validate_publication().unwrap();
    (owner, context)
}
