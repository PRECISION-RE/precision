//! Original live deadlines remain authoritative through trusted publication and evidence capture.

use std::sync::Arc;
use std::time::Duration;

use precision_clock::{Deadline, ManualClock};
use precision_resource_bounds::{
    BoundRole, ResourceBound, ResourceBounds, ResourceRunError, ResourceRunOwner,
};

#[test]
fn expiration_is_observed_at_publication_without_another_producer_checkpoint() {
    let bounds = ResourceBounds::builder().pass_time_budget_ms(100).build();
    let declarations = [(ResourceBound::PassTimeBudget, BoundRole::Attestation)]
        .into_iter()
        .collect();
    let owner = ResourceRunOwner::builder()
        .bounds(&bounds)
        .declarations(&declarations)
        .build();
    let clock = Arc::new(ManualClock::new());
    let resources = owner.resources();
    resources
        .bind_deadline(&Deadline::starting_with(
            clock.clone(),
            bounds.pass_time_budget(),
        ))
        .unwrap();
    owner.validate_publication().unwrap();
    clock.advance(Duration::from_millis(99));
    owner.validate_publication().unwrap();
    clock.advance(Duration::from_millis(1));
    let expected = ResourceRunError::Stopped {
        bound: ResourceBound::PassTimeBudget,
    };
    assert_eq!(owner.validate_publication(), Err(expected));
    assert_eq!(owner.attestation(), Err(expected));
    assert_eq!(resources.validate_publication(), Err(expected));
}

#[test]
fn rebinding_the_same_origin_is_idempotent_but_a_fresh_deadline_refuses_the_run() {
    let bounds = ResourceBounds::builder().pass_time_budget_ms(100).build();
    let declarations = [(ResourceBound::PassTimeBudget, BoundRole::Attestation)]
        .into_iter()
        .collect();
    let owner = ResourceRunOwner::builder()
        .bounds(&bounds)
        .declarations(&declarations)
        .build();
    let clock = Arc::new(ManualClock::new());
    let original = Deadline::starting_with(clock.clone(), bounds.pass_time_budget());
    let resources = owner.resources();
    resources.bind_deadline(&original).unwrap();
    resources.bind_deadline(&original.clone()).unwrap();
    clock.advance(Duration::from_millis(1));
    let replacement = Deadline::starting_with(clock, bounds.pass_time_budget());
    let expected = ResourceRunError::DeadlineOriginMismatch;
    assert_eq!(resources.bind_deadline(&replacement), Err(expected));
    assert_eq!(owner.validate_publication(), Err(expected));
    assert_eq!(owner.attestation(), Err(expected));
}
