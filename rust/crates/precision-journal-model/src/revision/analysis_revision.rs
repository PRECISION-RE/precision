use super::Sequence;
use precision_binary_model::InputIdentity;
use precision_wire_model_derive::WireModel;
use serde::{Deserialize, Serialize};

/// Coherent canonical, configured-view and derived publication identity.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, bon::Builder, Serialize, Deserialize, WireModel,
)]
#[serde(deny_unknown_fields)]
#[wire(view = AnalysisRevisionView)]
pub struct AnalysisRevision {
    /// Last canonical transaction.
    pub canonical: Sequence,
    /// Store incarnation, changed after loss or reconstruction.
    pub incarnation: InputIdentity,
    /// Checked derived publication counter.
    pub derived: Sequence,
    /// Complete explicitly selected configuration identity.
    pub view: InputIdentity,
}
