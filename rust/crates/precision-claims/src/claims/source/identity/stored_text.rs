use std::ops::ControlFlow;

use precision_wire_model::{ProjectionVisitError, SourceContext, SourcePosition, WireText};

use crate::claims::error::IdentityTextError;

/// Refusal of an original proved leaf or its identity callback.
#[doc(hidden)]
pub type StoredTextReplayFailure = ProjectionVisitError<IdentityTextError>;

/// Validated text inputs of an immutable native Claim, in identity order.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoredClaimTextLeaf {
    /// Producing tool name.
    ProducerName,
    /// Producing tool version.
    ProducerVersion,
    /// Attribution client.
    Client,
    /// Author retained by the attribution level.
    Author,
    /// Model retained by the attribution level.
    Model,
    /// Symbol name of a checked Name claim.
    Name,
    /// Optional evidence detail.
    Detail,
}

/// Borrows one already validated text leaf and its original source position.
#[doc(hidden)]
pub trait StoredClaimIdentityText<'source> {
    /// All identity leaves are present as proved plain extents or as proved absences.
    #[doc(hidden)]
    fn has_proved_plain_extents(&self) -> bool {
        false
    }

    /// Supplies an original, unescaped text leaf from the same checked declaration.
    fn leaf(&self, field: StoredClaimTextLeaf) -> Option<(SourcePosition, &'source str)>;

    /// Locates a validated leaf regardless of its original spelling.
    fn position(&self, field: StoredClaimTextLeaf) -> Option<SourcePosition>;

    /// Lends the original decoded leaf once, including escaped spellings.
    /// After checking the original leaf, admits the consumer's character
    /// workspace and selects its failure before retirement of that workspace.
    /// A borrowed UTF-8 leaf requires no character workspace.
    /// Returns false when the requested proved leaf is unavailable.
    ///
    /// # Errors
    /// Original source or consumer refusal.
    fn visit_leaf(
        &self,
        context: &SourceContext<'_>,
        field: StoredClaimTextLeaf,
        character_workspace: u64,
        visit: &mut dyn FnMut(WireText<'_>) -> Result<ControlFlow<()>, StoredTextReplayFailure>,
    ) -> Result<ControlFlow<(), bool>, StoredTextReplayFailure>;
}
