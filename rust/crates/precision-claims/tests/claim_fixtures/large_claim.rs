use precision_bounded_text::TextKind;
use precision_claims::{Claim, ClaimContent, CommentKind, CommentText, FactValue};

/// A complete valid claim carrying the maximum admitted comment metadata.
pub(crate) fn large_comment_claim(content: &ClaimContent) -> Claim {
    let mut content = serde_json::to_value(content).unwrap();
    content["value"] = serde_json::to_value(FactValue::Comment {
        text: CommentText::new("c".repeat(CommentKind::MAX_BYTES)).unwrap(),
    })
    .unwrap();
    let content: ClaimContent = serde_json::from_value(content).unwrap();
    Claim::new(content)
}
