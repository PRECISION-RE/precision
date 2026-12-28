//! A budget of default bounds for the tests of the searches.

use precision_pass_host::PassBudget;
use precision_resource_bounds::ResourceBounds;

pub(super) fn with_budget<R>(run: impl FnOnce(&PassBudget<'_>) -> R) -> R {
    let context = precision_fixtures::checked_pass_context(
        &ResourceBounds::default(),
        PassBudget::resource_declarations(),
    );
    run(&PassBudget::new(&context))
}
