use precision_binary_model::InputIdentity;

use crate::merge::evaluation::comparison::MergeValueEvaluation;

/// One input's ancestor membership and parsed membership comparison.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputMergeEvaluation {
    input: InputIdentity,
    base: bool,
    comparison: MergeValueEvaluation<bool>,
}

impl InputMergeEvaluation {
    pub(super) const fn new(
        input: InputIdentity,
        base: bool,
        comparison: MergeValueEvaluation<bool>,
    ) -> Self {
        Self {
            input,
            base,
            comparison,
        }
    }
    /// Exact binary input identity.
    #[must_use]
    pub const fn input(&self) -> InputIdentity {
        self.input
    }
    /// Whether the ancestor manifest included this input.
    #[must_use]
    pub const fn base(&self) -> bool {
        self.base
    }
    /// Actual parent, recomputed and committed membership with its clean-change classification.
    #[must_use]
    pub const fn comparison(&self) -> &MergeValueEvaluation<bool> {
        &self.comparison
    }
}
