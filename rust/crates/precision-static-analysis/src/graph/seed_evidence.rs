use super::SeedOrigin;
use bon::Builder;
use precision_binary_model::VirtualAddress;
use serde::{Deserialize, Serialize};

/// Origin of a function candidate and its optional supporting address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Builder, Serialize, Deserialize)]
pub struct SeedEvidence {
    /// Kind of evidence.
    pub origin: SeedOrigin,
    /// Supporting instruction, metadata descriptor or method slot, according to the origin.
    pub source: Option<VirtualAddress>,
}
