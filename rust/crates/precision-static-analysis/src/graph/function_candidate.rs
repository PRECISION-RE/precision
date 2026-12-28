use super::{BasicBlock, SeedEvidence};
use bon::Builder;
use precision_binary_model::VirtualAddress;
use serde::{Deserialize, Serialize};

/// Reachable body hypothesis; shared blocks can belong to several candidates.
#[derive(Debug, Clone, PartialEq, Eq, Builder, Serialize, Deserialize)]
pub struct FunctionCandidate {
    /// Candidate entry address.
    pub entry: VirtualAddress,
    /// Every seed supporting this entry.
    pub evidence: Vec<SeedEvidence>,
    /// Body blocks, ordered by address rather than execution.
    pub blocks: Vec<BasicBlock>,
    /// Entry-jump thunk hypothesis; a leading jump does not prove a separate body.
    pub thunk: Option<super::TransferResolution>,
}
