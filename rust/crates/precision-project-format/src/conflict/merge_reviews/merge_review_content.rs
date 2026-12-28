use precision_attribution::TrackedAttribution;
use serde::{Deserialize, Serialize};

use super::MergeResolution;
use crate::MergeRecord;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct MergeReviewContent<Record = MergeRecord> {
    pub(super) record: Record,
    pub(super) reviewed_by: TrackedAttribution,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) resolution: Option<MergeResolution>,
}
