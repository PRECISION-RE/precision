use super::{CurrentConflict, ReviewedConflict};
use crate::OperationError;
use precision_claims::ConflictId;

/// Current arbitration evidence and every retained review for one stable conflict identity.
///
/// A retained review file that cannot be read leaves its conflict listed with a [`Self::history_refusal`]; the
/// other conflicts of the same listing are unaffected.
#[derive(Debug, bon::Builder)]
pub struct ConflictDetails {
    id: ConflictId,
    current: Option<CurrentConflict>,
    reviews: Vec<ReviewedConflict>,
    history_refusal: Option<OperationError>,
}
impl ConflictDetails {
    /// Stable identity shared by current and historical conflict evidence.
    #[must_use]
    pub const fn id(&self) -> ConflictId {
        self.id
    }
    /// Current complete evidence, absent when only history remains.
    #[must_use]
    pub const fn current(&self) -> Option<&CurrentConflict> {
        self.current.as_ref()
    }
    /// Original retained reviews in canonical record order.
    ///
    /// Empty when [`Self::history_refusal`] is set: the retained reviews could not be read.
    #[must_use]
    pub fn reviews(&self) -> &[ReviewedConflict] {
        &self.reviews
    }
    /// Typed cause of an unreadable retained review file, absent when the history is complete.
    #[must_use]
    pub const fn history_refusal(&self) -> Option<&OperationError> {
        self.history_refusal.as_ref()
    }
}
