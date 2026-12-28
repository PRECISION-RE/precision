use std::collections::BTreeMap;

use precision_claims::NamespaceId;
use precision_resource_bounds::RunAttestation;

/// Coherent arbitration and separate producing evidence for trusted status projection.
#[derive(Debug, bon::Builder)]
pub struct AnalysisStatusSnapshot {
    /// Producer-readable semantic snapshot without private resource evidence.
    pub arbitration: super::ArbitrationSnapshot,
    /// Original producing capacities outside namespace identity.
    pub attestations: BTreeMap<NamespaceId, RunAttestation>,
}
