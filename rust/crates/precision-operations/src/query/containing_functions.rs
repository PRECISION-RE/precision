use precision_binary_model::{StageAddress, VirtualAddress};
use precision_claims::ClaimId;
use precision_pass_host::{PassBudget, PassStop};

use super::{AddressPlacement, QueryView, RowSupport};

/// One function holding an address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HoldingFunction {
    /// Runtime address of its entry.
    pub entry: VirtualAddress,
    /// Whether the report's blocks hold the address, or claims do, or claims disagree.
    pub support: RowSupport,
    /// Claims stating the coverage of the entry.
    pub claims: Vec<ClaimId>,
}

/// The functions holding one address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainingFunctions {
    /// Runtime form of the queried address, absent for a file offset the image maps nowhere.
    pub address: Option<VirtualAddress>,
    /// Where the queried address stands.
    pub placement: AddressPlacement,
    /// The holding functions in entry order.
    pub functions: Vec<HoldingFunction>,
}

impl QueryView {
    /// The functions holding `address`, by their claimed coverage, and by the report's blocks without one.
    ///
    /// # Errors
    ///
    /// The stop of the query's budget.
    pub fn containing_functions(
        &self,
        address: StageAddress,
        budget: &PassBudget<'_>,
    ) -> Result<ContainingFunctions, PassStop> {
        let (runtime, placement) = AddressPlacement::locate(self.image(), address);
        let overlay = self.overlay(budget)?;
        let functions = runtime.map_or_default(|runtime| {
            overlay
                .holding(&self.report().index().holding(runtime), runtime)
                .into_iter()
                .map(|(entry, support, claims)| HoldingFunction {
                    entry,
                    support,
                    claims,
                })
                .collect()
        });
        Ok(ContainingFunctions {
            address: runtime,
            placement,
            functions,
        })
    }
}
