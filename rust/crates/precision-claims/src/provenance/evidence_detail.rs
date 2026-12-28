use precision_bounded_text::{BoundedText, TextKind, TextShape};

use super::constants::MAX_EVIDENCE_DETAIL_BYTES;

/// Kind of bounded text held by an evidence detail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EvidenceDetailKind {}

impl TextKind for EvidenceDetailKind {
    const LABEL: &'static str = "evidence detail";
    const MAX_BYTES: usize = MAX_EVIDENCE_DETAIL_BYTES;
    const SHAPE: TextShape = TextShape::MultiLine;
}

/// Reason a producer gives for a claim.
pub type EvidenceDetail = BoundedText<EvidenceDetailKind>;
