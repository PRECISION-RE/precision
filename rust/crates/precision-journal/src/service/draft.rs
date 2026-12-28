use bon::Builder;
use precision_attribution::TrackedAttribution;

use crate::entry::{
    ConflictChange, EntityChange, EvidenceChange, ManifestChange, MergeReviewChange, OperationKind,
};
use crate::revision::RevisionName;

/// An entry that has no sequence number yet.
#[derive(Debug, Builder)]
pub(super) struct Draft {
    pub(super) base: Option<RevisionName>,
    pub(super) attribution: TrackedAttribution,
    pub(super) operation: OperationKind,
    pub(super) changes: Vec<EntityChange>,
    #[builder(default)]
    pub(super) conflicts: Vec<ConflictChange>,
    #[builder(default)]
    pub(super) merge_reviews: Vec<MergeReviewChange>,
    #[builder(default)]
    pub(super) evidence: Vec<EvidenceChange>,
    pub(super) manifest: Option<ManifestChange>,
}
