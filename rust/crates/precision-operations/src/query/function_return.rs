use precision_binary_model::ImageStage;
use precision_claims::{ClaimId, ReturnBehavior};

use super::RowSupport;

/// One return property effective claims give a function, at the stage it was decided at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionReturn {
    /// Whether execution can return to the caller.
    pub behavior: ReturnBehavior,
    /// Stage of the address it was decided at.
    pub stage: ImageStage,
    /// Claimed, or contested when claims tie at that stage.
    pub support: RowSupport,
    /// Claims asserting it.
    pub claims: Vec<ClaimId>,
}
