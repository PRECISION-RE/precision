use bon::Builder;
use precision_binary_model::VirtualAddress;
use serde::{Deserialize, Serialize};

use crate::MsvcMetadataError;

/// Typed refusal for a recognized metadata candidate; other candidates remain usable.
#[derive(Debug, Builder, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MsvcMetadataDiagnostic {
    /// Address of the metadata candidate that was refused.
    pub address: VirtualAddress,
    /// Exact structural refusal.
    pub cause: MsvcMetadataError,
}
