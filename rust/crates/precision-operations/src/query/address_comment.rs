use precision_binary_model::{ImageStage, VirtualAddress};
use precision_claims::{ClaimId, SourceClass};

/// One comment effective claims give an address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddressComment {
    /// Runtime address the comment is at.
    pub address: VirtualAddress,
    /// The comment.
    pub text: String,
    /// Stage of the address it was written at.
    pub stage: ImageStage,
    /// Class of the source of the claim.
    pub source: SourceClass,
    /// The claim that asserts it.
    pub claim: ClaimId,
}
