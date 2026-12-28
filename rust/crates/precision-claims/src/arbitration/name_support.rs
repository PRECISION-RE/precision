use serde::Serialize;

use crate::claims::ClaimId;
use crate::value::SymbolName;

/// A name and the claims that assert it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, precision_wire_model_derive::WireModel)]
#[wire(view = NameSupportView)]
pub struct NameSupport {
    name: SymbolName,
    claims: Vec<ClaimId>,
}

#[bon::bon]
impl NameSupport {
    /// Name asserted by `claims`, which must be sorted.
    #[must_use]
    #[builder]
    pub fn new(name: SymbolName, claims: Vec<ClaimId>) -> Self {
        Self { name, claims }
    }

    /// The name.
    #[must_use]
    pub const fn name(&self) -> &SymbolName {
        &self.name
    }

    /// Claims asserting the name, sorted.
    #[must_use]
    pub fn claims(&self) -> &[ClaimId] {
        &self.claims
    }
}
