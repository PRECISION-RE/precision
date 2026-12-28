use precision_claims::Policy;

use crate::merge::evaluation::comparison::MergeValueEvaluation;

/// Ancestor policy and exact parsed-value comparison of the committed policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyMergeEvaluation {
    base: Option<Policy>,
    comparison: MergeValueEvaluation<Policy>,
}

impl PolicyMergeEvaluation {
    pub(super) const fn new(
        base: Option<Policy>,
        comparison: MergeValueEvaluation<Policy>,
    ) -> Self {
        Self { base, comparison }
    }
    /// Original policy, absent when the manifest has no ancestor.
    #[must_use]
    pub const fn base(&self) -> Option<&Policy> {
        self.base.as_ref()
    }
    /// Actual parent, recomputed and committed policy values with exact record admission.
    #[must_use]
    pub const fn comparison(&self) -> &MergeValueEvaluation<Policy> {
        &self.comparison
    }
}
