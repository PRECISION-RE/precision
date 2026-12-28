use super::TypeComparison;

/// A type comparison retained with its admitted definition backing and frame.
#[derive(Debug)]
pub struct ScopedTypeComparison<G> {
    pub(super) comparison: TypeComparison,
    pub(super) _backing: Option<G>,
    pub(super) _frame: G,
}

impl<G> ScopedTypeComparison<G> {
    /// Borrows the immutable wire representation while its original grants remain live.
    #[must_use]
    pub fn wire_view(&self) -> super::TypeComparisonView<'_> {
        self.comparison.wire_view()
    }
    /// Comparison while its original backing and frame guards remain live.
    #[must_use]
    pub fn comparison(&self) -> &TypeComparison {
        &self.comparison
    }
}
