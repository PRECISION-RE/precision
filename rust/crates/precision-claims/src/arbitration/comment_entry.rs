use bon::Builder;
use serde::Serialize;

use crate::claims::ClaimId;
use crate::provenance::EvidenceClass;
use crate::value::CommentText;

/// One kept comment.
#[derive(
    Debug, Clone, PartialEq, Eq, Hash, Builder, Serialize, precision_wire_model_derive::WireModel,
)]
#[wire(view = CommentEntryView)]
pub struct CommentEntry {
    claim: ClaimId,
    text: CommentText,
    evidence: EvidenceClass,
}

impl CommentEntry {
    /// Claim that asserts the comment.
    #[must_use]
    pub const fn claim(&self) -> ClaimId {
        self.claim
    }

    /// The comment.
    #[must_use]
    pub const fn text(&self) -> &CommentText {
        &self.text
    }

    /// Evidence class of the claim.
    #[must_use]
    pub const fn evidence(&self) -> EvidenceClass {
        self.evidence
    }
}
