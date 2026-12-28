use precision_journal::{DerivedError, JournalError};
use std::ops::ControlFlow;
use std::sync::Arc;

use super::support::{publish_fixture, select_request};
use crate::common::Project;
use crate::common::native_publication::native_fixture;

fn context() -> (
    precision_pass_host::PassContext,
    Arc<precision_clock::ManualClock>,
    precision_resource_bounds::ResourceBounds,
) {
    context_under(precision_resource_bounds::ResourceBounds::default())
}

pub(super) fn context_under(
    bounds: precision_resource_bounds::ResourceBounds,
) -> (
    precision_pass_host::PassContext,
    Arc<precision_clock::ManualClock>,
    precision_resource_bounds::ResourceBounds,
) {
    let mut declarations = precision_pass_host::PassBudget::resource_declarations();
    declarations.declare(
        precision_resource_bounds::ResourceBound::PassTimeBudget,
        precision_resource_bounds::BoundRole::Attestation,
    );
    let owner = precision_resource_bounds::ResourceRunOwner::builder()
        .bounds(&bounds)
        .declarations(&declarations)
        .build();
    let clock = Arc::new(precision_clock::ManualClock::new());
    let context = precision_pass_host::PassContext::builder()
        .resources(owner.resources())
        .deadline(precision_pass_host::Deadline::starting_with(
            clock.clone(),
            bounds.pass_time_budget(),
        ))
        .build();
    (context, clock, bounds)
}

#[test]
fn selected_recipes_visit_only_current_selections_and_bind_the_complete_revision() {
    let project = Project::new();
    let (context, _, _) = context();
    let selected = native_fixture(&[0xc3]);
    let recipe = selected.recipe.clone();
    let (namespace, _) = publish_fixture(&project.journal, selected);
    publish_fixture(&project.journal, native_fixture(&[0x90, 0xc3]));
    assert!(
        project
            .journal
            .append(&select_request(&recipe))
            .unwrap()
            .is_continue()
    );
    let ControlFlow::Continue(headers) = project.journal.selection_headers().unwrap() else {
        panic!("selection headers stopped");
    };
    let expected = headers.revision;
    let mut visited = Vec::new();
    let revision = project
        .journal
        .visit_selected_current_recipes(&context, |selection, stored| {
            assert!(matches!(
                stored.matches(&recipe)?,
                ControlFlow::Continue(true)
            ));
            visited.push(selection.namespace);
            Ok::<_, JournalError>(ControlFlow::Continue(()))
        })
        .unwrap();
    assert_eq!(visited, vec![namespace]);
    let ControlFlow::Continue(Ok(revision)) = revision else {
        panic!("selected recipes stopped");
    };
    assert_eq!(revision, expected);
}

#[test]
fn selected_recipes_compare_the_complete_realisation_and_preserve_callback_refusals() {
    let project = Project::new();
    let (context, _, _) = context();
    let fixture = native_fixture(&[0xc3]);
    let recipe = fixture.recipe.clone();
    publish_fixture(&project.journal, fixture);
    assert!(
        project
            .journal
            .append(&select_request(&recipe))
            .unwrap()
            .is_continue()
    );
    let mut changed = recipe.clone();
    changed
        .decoder
        .frozen_inputs
        .push(precision_reproducibility::FrozenInputIdentity::of_content(
            b"other producing material",
        ));
    let mut calls = 0;
    let refused = project
        .journal
        .visit_selected_current_recipes(&context, |_, stored| {
            calls += 1;
            assert!(matches!(
                stored.matches(&recipe)?,
                ControlFlow::Continue(true)
            ));
            assert!(matches!(
                stored.matches(&changed)?,
                ControlFlow::Continue(false)
            ));
            Err(DerivedError::RevisionExhausted.into())
        })
        .unwrap();
    assert_eq!(calls, 1);
    assert!(matches!(
        refused,
        ControlFlow::Continue(Err(JournalError::Derived(DerivedError::RevisionExhausted)))
    ));
    let completed = project
        .journal
        .visit_selected_current_recipes(&context, |_, stored| {
            assert!(matches!(
                stored.matches(&recipe)?,
                ControlFlow::Continue(true)
            ));
            Ok::<_, JournalError>(ControlFlow::Continue(()))
        })
        .unwrap();
    assert!(matches!(completed, ControlFlow::Continue(Ok(_))));
}

#[test]
fn selected_recipes_leave_unproduced_selections_out_of_the_callback() {
    let project = Project::new();
    let (context, _, _) = context();
    let fixture = native_fixture(&[0xc3]);
    let appended = project
        .journal
        .append(&select_request(&fixture.recipe))
        .unwrap();
    assert!(appended.is_continue());
    let mut visited = false;
    let revision = project
        .journal
        .visit_selected_current_recipes(&context, |_, _| {
            visited = true;
            Ok::<_, JournalError>(ControlFlow::Continue(()))
        })
        .unwrap();
    assert!(!visited);
    let ControlFlow::Continue(headers) = project.journal.selection_headers().unwrap() else {
        panic!("selection headers stopped");
    };
    let ControlFlow::Continue(Ok(revision)) = revision else {
        panic!("selected recipes stopped");
    };
    assert_eq!(revision, headers.revision);
    project
        .journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let completed = project
        .journal
        .visit_selected_current_recipes(&context, |_, _| -> Result<ControlFlow<()>, JournalError> {
            panic!("a pending namespace cannot be treated as a current recipe")
        })
        .unwrap();
    assert!(matches!(completed, ControlFlow::Continue(Ok(_))));
}

#[test]
fn selected_recipe_consumer_value_precedes_later_deadline() {
    let project = Project::new();
    let fixture = native_fixture(&[0xc3]);
    let recipe = fixture.recipe.clone();
    publish_fixture(&project.journal, fixture);
    assert!(
        project
            .journal
            .append(&select_request(&recipe))
            .unwrap()
            .is_continue()
    );
    let (context, clock, bounds) = context();
    let mut calls = 0;
    let outcome = project
        .journal
        .visit_selected_current_recipes(&context, |_, _| -> Result<ControlFlow<()>, usize> {
            calls += 1;
            clock.advance(bounds.pass_time_budget());
            Err::<ControlFlow<()>, _>(17_usize)
        })
        .unwrap();
    assert_eq!(outcome, ControlFlow::Continue(Err(17)));
    assert_eq!(calls, 1);
}

#[test]
fn earlier_typed_stop_prevents_selected_recipe_publication() {
    let project = Project::new();
    let fixture = native_fixture(&[0xc3]);
    let request = select_request(&fixture.recipe);
    let sequence = project.journal.last_sequence().unwrap();
    let stopped = precision_wire_model::with_typed_failure_scope(|capture| {
        assert_eq!(capture.capture(), Ok(true));
        assert!(matches!(
            project.journal.append(&request),
            Ok(ControlFlow::Break(()))
        ));
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(
        matches!(stopped, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
    );
    assert_eq!(project.journal.last_sequence().unwrap(), sequence);
}

#[test]
fn selected_revision_retains_exact_original_account_with_live_sibling() {
    use precision_resource_bounds::{
        ResourceBound, ResourceBoundError, ResourceRunError, ScopedMemory,
    };

    let project = Project::new();
    let (context, _, bounds) = context();
    let memory = ScopedMemory::new(&context);
    let sibling = memory.reserve(32).unwrap();
    let outcome = project
        .journal
        .visit_selected_current_recipes(
            &context,
            |_, _| -> Result<ControlFlow<()>, std::convert::Infallible> {
                panic!("empty selection must not visit a recipe")
            },
        )
        .unwrap();
    assert!(matches!(outcome, ControlFlow::Continue(Ok(_))));
    let limit = bounds.limit(ResourceBound::PassMemory);
    let retained = size_of::<precision_journal::AnalysisRevision>() as u64;
    assert!(context.check_memory_overlap(limit - retained - 32).is_ok());
    assert!(matches!(
        context.check_memory_overlap(limit - retained - 32 + 1),
        Err(ResourceRunError::Resource(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory, limit: actual, attempted,
        })) if actual == limit && attempted == limit + 1
    ));
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn selected_recipe_consumer_failure_releases_the_unreturned_revision_slot() {
    use precision_resource_bounds::{
        ResourceBound, ResourceBoundError, ResourceRunError, ScopedMemory,
    };

    let project = Project::new();
    let fixture = native_fixture(&[0xc3]);
    let recipe = fixture.recipe.clone();
    publish_fixture(&project.journal, fixture);
    assert!(
        project
            .journal
            .append(&select_request(&recipe))
            .unwrap()
            .is_continue()
    );
    let (context, _, bounds) = context();
    let memory = ScopedMemory::new(&context);
    let sibling = memory.reserve(32).unwrap();
    let outcome = project
        .journal
        .visit_selected_current_recipes(&context, |_, _| Err::<ControlFlow<()>, _>(17_usize))
        .unwrap();
    assert_eq!(outcome, ControlFlow::Continue(Err(17)));
    let limit = bounds.limit(ResourceBound::PassMemory);
    assert!(context.check_memory_overlap(limit - 32).is_ok());
    assert!(matches!(
        context.check_memory_overlap(limit - 32 + 1),
        Err(ResourceRunError::Resource(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory, limit: actual, attempted,
        })) if actual == limit && attempted == limit + 1
    ));
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}
