use precision_binary_model::InputIdentity;
use serde::{Deserialize, Serialize};

/// Actual admitted semantic collections of one finite native fixture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, bon::Builder)]
#[serde(deny_unknown_fields)]
pub struct NativeSemanticsFixture {
    /// Input bytes executed by the production composition.
    pub input: InputIdentity,
    /// Canonical identity of the complete deterministic native report.
    pub report: InputIdentity,
    /// Published assertions.
    pub claims: usize,
    /// Complete certificate observations.
    pub reads: usize,
    /// Qualified reference relations.
    pub references: usize,
    /// Consulted return addresses.
    pub return_reads: usize,
    /// Consulted return-property selectors.
    pub return_queries: usize,
    /// Typed per-item qualification refusals retained in the output.
    pub refusals: usize,
}
