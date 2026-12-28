use precision_pass_host::{Deadline, PassContext};
use precision_resource_bounds::{
    BoundDeclarations, BoundRole, ResourceBound, ResourceBounds, ResourceRunOwner,
};

/// Checked test execution with caller-owned reach declarations and a matching deadline.
///
/// Caught-error tests validate the context's shared resources before accepting output.
pub fn checked_pass_context(
    bounds: &ResourceBounds,
    declarations: BoundDeclarations,
) -> PassContext {
    checked_pass_context_with_deadline(
        bounds,
        declarations,
        Deadline::starting_now(bounds.pass_time_budget()),
    )
}

/// Checked test resources bound to the supplied deadline and caller-owned reach declarations.
pub fn checked_pass_context_with_deadline(
    bounds: &ResourceBounds,
    mut declarations: BoundDeclarations,
    deadline: Deadline,
) -> PassContext {
    declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
    let owner = ResourceRunOwner::builder()
        .bounds(bounds)
        .declarations(&declarations)
        .build();
    PassContext::builder()
        .resources(owner.resources())
        .deadline(deadline)
        .build()
}
