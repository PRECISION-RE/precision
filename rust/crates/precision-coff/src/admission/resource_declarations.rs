use precision_pass_host::PassBudget;
use precision_resource_bounds::{BoundDeclarations, BoundRole, ResourceBound};

pub(crate) fn resource_declarations() -> BoundDeclarations {
    let mut declarations = PassBudget::resource_declarations();
    declarations.declare(ResourceBound::InputSize, BoundRole::Attestation);
    declarations
}
