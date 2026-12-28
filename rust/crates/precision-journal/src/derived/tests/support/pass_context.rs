use std::sync::Arc;

use precision_pass_host::{Deadline, PassBudget, PassContext};
use precision_resource_bounds::{BoundRole, ResourceBound, ResourceBounds, ResourceRunOwner};

pub(crate) fn pass_context(bounds: &ResourceBounds) -> PassContext {
    let mut declarations = PassBudget::resource_declarations();
    declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
    let owner = ResourceRunOwner::builder()
        .bounds(bounds)
        .declarations(&declarations)
        .build();
    PassContext::builder()
        .resources(owner.resources())
        .deadline(Deadline::starting_with(
            Arc::new(precision_clock::ManualClock::new()),
            bounds.pass_time_budget(),
        ))
        .build()
}
