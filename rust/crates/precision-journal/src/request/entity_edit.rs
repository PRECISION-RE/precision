use precision_claims::Element;

use super::claim_edit::ClaimEdit;

/// The edits to apply to the file of one element.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntityEdit {
    element: Element,
    edits: Vec<ClaimEdit>,
}

impl EntityEdit {
    /// Edits `edits` of the file of `element`, applied in order.
    #[must_use]
    pub const fn new(element: Element, edits: Vec<ClaimEdit>) -> Self {
        Self { element, edits }
    }

    /// Element whose file is edited.
    #[must_use]
    pub const fn element(&self) -> Element {
        self.element
    }

    /// The edits, in the order they apply.
    #[must_use]
    pub fn edits(&self) -> &[ClaimEdit] {
        &self.edits
    }
}
