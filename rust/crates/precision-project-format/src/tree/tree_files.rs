use crate::{ConflictFile, EntityFile, EvidencePath, MergeRecordId, MergeReviewFile, RejectedFile};
use precision_claims::{ConflictId, Element};
use std::collections::BTreeMap;

/// Imported canonical record domains and per-file failures during a tree walk.
#[derive(Default)]
pub(super) struct TreeFiles {
    pub entities: BTreeMap<Element, EntityFile>,
    pub conflicts: BTreeMap<ConflictId, ConflictFile>,
    pub merge_reviews: BTreeMap<MergeRecordId, MergeReviewFile>,
    /// Evidence bytes as stored, verified against their address on first use.
    pub evidence: BTreeMap<EvidencePath, Vec<u8>>,
    pub rejected: Vec<RejectedFile>,
}
