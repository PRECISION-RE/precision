use super::AnalysisDiagnosticKind;
use bon::Builder;
use precision_binary_model::VirtualAddress;
use serde::{Deserialize, Serialize};

/// Incomplete or conflicting instruction evidence at one address.
#[derive(Debug, Builder, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnalysisDiagnostic {
    /// Address whose interpretation is uncertain.
    pub address: VirtualAddress,
    /// Typed reason.
    pub kind: AnalysisDiagnosticKind,
}
