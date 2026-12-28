use precision_binary_model::VirtualAddress;
use precision_pass_host::{Pass, PassBudget, PassContext, PassIdentity, PassStop};
use precision_resource_bounds::BoundDeclarations;

use crate::NativeProducerError;

#[cfg(test)]
mod tests;

/// Native request entries retained under the caller's checked execution context.
#[derive(Debug, bon::Builder)]
pub(super) struct RecipeAdmissionPass<'a> {
    identity: PassIdentity,
    additional_entries: &'a [VirtualAddress],
}

impl Pass for RecipeAdmissionPass<'_> {
    type Output = Vec<VirtualAddress>;

    fn identity(&self) -> &PassIdentity {
        &self.identity
    }

    fn resource_declarations(&self) -> BoundDeclarations {
        PassBudget::resource_declarations()
    }

    fn run(
        &self,
        context: &PassContext,
    ) -> Result<std::ops::ControlFlow<(), Self::Output>, PassStop> {
        let mut budget = PassBudget::new(context);
        budget.charge_entries(self.additional_entries.len() as u64)?;
        budget.charge_payload(size_of_val(self.additional_entries))?;
        let mut entries = Vec::new();
        entries
            .try_reserve_exact(self.additional_entries.len())
            .map_err(|source| PassStop::failed(NativeProducerError::RecipeAllocation(source)))?;
        entries.extend_from_slice(self.additional_entries);
        budget.checkpoint()?;
        Ok(std::ops::ControlFlow::Continue(entries))
    }
}
