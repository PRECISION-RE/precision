use precision_pass_host::{Deadline, PassContext};
use precision_resource_bounds::{BoundRole, ResourceBound, ResourceBounds, ResourceRunOwner};

use crate::LoaderBudget;

pub(crate) fn loading_context(bounds: ResourceBounds) -> PassContext {
    let mut declarations = LoaderBudget::resource_declarations();
    declarations.declare(ResourceBound::InputSize, BoundRole::Attestation);
    declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
    let owner = ResourceRunOwner::builder()
        .bounds(&bounds)
        .declarations(&declarations)
        .build();
    PassContext::builder()
        .resources(owner.resources())
        .deadline(Deadline::starting_now(bounds.pass_time_budget()))
        .build()
}
