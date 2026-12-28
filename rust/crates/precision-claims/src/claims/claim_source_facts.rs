use crate::{ClaimId, Element};

/// Fixed identity and subject supplied by one validated stored-claim projection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClaimSourceFacts {
    id: ClaimId,
    element: Element,
}

impl ClaimSourceFacts {
    pub(super) const fn from_validated(id: ClaimId, element: Element) -> Self {
        Self { id, element }
    }

    /// Identifier checked against the complete normalized content.
    #[must_use]
    pub const fn id(&self) -> ClaimId {
        self.id
    }

    /// Completely validated semantic subject.
    #[must_use]
    pub const fn element(&self) -> Element {
        self.element
    }
}
