use precision_claims::{NamespaceId, SelectedAnalysis};

use crate::merge::evaluation::comparison::MergeValueEvaluation;

/// One namespace's optional ancestor selection and exact parsed-value comparison.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectionMergeEvaluation {
    namespace: NamespaceId,
    base: Option<SelectedAnalysis>,
    comparison: MergeValueEvaluation<Option<SelectedAnalysis>>,
}

impl SelectionMergeEvaluation {
    pub(super) const fn new(
        namespace: NamespaceId,
        base: Option<SelectedAnalysis>,
        comparison: MergeValueEvaluation<Option<SelectedAnalysis>>,
    ) -> Self {
        Self {
            namespace,
            base,
            comparison,
        }
    }
    /// Namespace shared by all compared selections.
    #[must_use]
    pub const fn namespace(&self) -> NamespaceId {
        self.namespace
    }
    /// Original selection, absent when the namespace was unselected.
    #[must_use]
    pub const fn base(&self) -> Option<&SelectedAnalysis> {
        self.base.as_ref()
    }
    /// Optional values retain explicit absence in actual parents, recomputation and committed content.
    #[must_use]
    pub const fn comparison(&self) -> &MergeValueEvaluation<Option<SelectedAnalysis>> {
        &self.comparison
    }
}
