use precision_pass_host::{PassBudget, PassContext, PassStop};
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{
    BoundRole, ResourceBound, ResourceBoundError, ResourceBounds, ResourceRunError,
    ResourceRunOwner,
};

fn listing_context() -> (
    ResourceRunOwner,
    PassContext,
    std::sync::Arc<precision_clock::ManualClock>,
    ResourceBounds,
) {
    let bounds = ResourceBounds::default();
    let mut declarations = PassBudget::resource_declarations();
    declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
    let owner = ResourceRunOwner::builder()
        .bounds(&bounds)
        .declarations(&declarations)
        .build();
    let clock = std::sync::Arc::new(precision_clock::ManualClock::new());
    let context = PassContext::builder()
        .resources(owner.resources())
        .deadline(precision_clock::Deadline::starting_with(
            clock.clone(),
            bounds.pass_time_budget(),
        ))
        .build();
    (owner, context, clock, bounds)
}

#[test]
fn source_and_retained_output_share_the_original_memory_limit() {
    let bounds = ResourceBounds::builder().pass_memory_bytes(10).build();
    let mut declarations = PassBudget::resource_declarations();
    declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
    let owner = ResourceRunOwner::builder()
        .bounds(&bounds)
        .declarations(&declarations)
        .build();
    let context = PassContext::builder()
        .resources(owner.resources())
        .deadline(precision_clock::Deadline::starting_now(
            bounds.pass_time_budget(),
        ))
        .build();
    let memory = ScopedMemory::new(&context);
    let mut budget = PassBudget::new(&context);
    budget.charge_payload(6).unwrap();
    let held = memory.reserve(4).unwrap();
    assert!(matches!(
        memory.reserve(1),
        Err(ResourceRunError::Resource(
            ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit: 10,
                attempted: 11
            }
        ))
    ));
    drop(held);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn adopted_output_remains_charged_with_an_independent_live_sibling() {
    let bounds = ResourceBounds::builder().pass_memory_bytes(10).build();
    let mut declarations = PassBudget::resource_declarations();
    declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
    let owner = ResourceRunOwner::builder()
        .bounds(&bounds)
        .declarations(&declarations)
        .build();
    let context = PassContext::builder()
        .resources(owner.resources())
        .deadline(precision_clock::Deadline::starting_now(
            bounds.pass_time_budget(),
        ))
        .build();
    let memory = ScopedMemory::new(&context);
    let mut budget = PassBudget::new(&context);
    budget.charge_payload(4).unwrap();
    let sibling = memory.reserve(3).unwrap();
    let mut output = memory.reserve(2).unwrap();
    assert!(output.adopt().unwrap());
    assert_eq!(memory.retained_bytes(), 3);
    budget.charge_payload(1).unwrap();
    assert!(matches!(
        budget.charge_payload(1),
        Err(PassStop::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            limit: 10,
            attempted: 11
        }))
    ));
    drop(output);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
    budget.charge_payload(3).unwrap();
    assert!(matches!(
        budget.charge_payload(1),
        Err(PassStop::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            limit: 10,
            attempted: 11
        }))
    ));
}

#[test]
fn stopped_projection_precedes_a_later_deadline() {
    use std::ops::ControlFlow;
    let (owner, context, clock, bounds) = listing_context();
    let outcome = super::Operations::<
        precision_store_redb::RedbStore,
        precision_version_control_gix::GixVersionControl,
    >::project_listing(&owner, &context, vec![1_u64], Vec::as_slice, |_, _| {
        clock.advance(bounds.pass_time_budget());
        Ok::<_, crate::OperationError>(ControlFlow::<(), ()>::Break(()))
    });
    assert!(matches!(outcome, Ok(ControlFlow::Break(()))));
}

#[test]
fn projection_failure_precedes_a_later_deadline() {
    use std::ops::ControlFlow;
    let (owner, context, clock, bounds) = listing_context();
    let outcome = super::Operations::<
        precision_store_redb::RedbStore,
        precision_version_control_gix::GixVersionControl,
    >::project_listing(&owner, &context, vec![1_u64], Vec::as_slice, |_, _| {
        clock.advance(bounds.pass_time_budget());
        Err::<ControlFlow<(), ()>, _>(17_usize)
    });
    assert!(matches!(outcome, Ok(ControlFlow::Continue(Err(17)))));
}
