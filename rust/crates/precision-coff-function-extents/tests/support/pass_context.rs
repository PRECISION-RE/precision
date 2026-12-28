//! The pass context of the extents tests: the default bounds with their time budget.

use precision_pass_host::PassContext;
use precision_resource_bounds::ResourceBounds;

/// A pass context with the default bounds and time budget.
pub(crate) fn context() -> PassContext {
    let bounds = ResourceBounds::default();
    precision_fixtures::checked_pass_context(
        &bounds,
        precision_coff_function_extents::CoffFunctionExtents::resource_declarations(),
    )
}
