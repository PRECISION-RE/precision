use crate::TransferResolution;
use precision_pass_host::{PassBudget, PassStop};

/// Complete nested resolution retained or copied under the caller's original budget.
pub(crate) fn charge_transfer_resolution(
    resolution: Option<&TransferResolution>,
    budget: &mut PassBudget<'_>,
) -> Result<(), PassStop> {
    if let Some(resolution) = resolution {
        budget.charge::<TransferResolution>(0)?;
        for _ in &resolution.path {
            budget.charge::<precision_binary_model::VirtualAddress>(0)?;
        }
    }
    Ok(())
}
