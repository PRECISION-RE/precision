use serde::Deserialize;

use super::merge_review_content::MergeReviewContent;
use crate::MergeRecord;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct MergeReviewWire<Record = MergeRecord> {
    pub(super) merge_review: MergeReviewContent<Record>,
}
