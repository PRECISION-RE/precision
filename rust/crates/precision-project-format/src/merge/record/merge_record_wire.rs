use serde::Deserialize;

use super::{MergeEvidence, MergeProvenance};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct MergeRecordWire {
    pub(super) merge: MergeEvidence,
    #[serde(default)]
    pub(super) provenance: Vec<MergeProvenance>,
}
