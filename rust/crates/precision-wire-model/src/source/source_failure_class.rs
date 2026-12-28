/// Model-owned disposition of a borrowed source failure.
///
/// A semantic rejection does not establish damage to persisted input.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[must_use]
pub enum SourceFailureClass {
    /// Source representation is rejected by the model's semantic contract.
    SemanticRejection,
    /// Projection or resource machinery refused the operation.
    Operational,
    /// The model cannot establish either disposition.
    Unknown,
}

impl SourceFailureClass {
    /// Combines the refusals of both alternatives without discarding an operational cause.
    pub fn alternatives(self, other: Self) -> Self {
        match (self, other) {
            (Self::Operational, _) | (_, Self::Operational) => Self::Operational,
            (Self::SemanticRejection, Self::SemanticRejection) => Self::SemanticRejection,
            _ => Self::Unknown,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::SourceFailureClass::{Operational, SemanticRejection, Unknown};

    #[test]
    fn alternatives_require_both_semantic_rejections() {
        assert_eq!(
            SemanticRejection.alternatives(SemanticRejection),
            SemanticRejection
        );
        assert_eq!(SemanticRejection.alternatives(Unknown), Unknown);
        assert_eq!(Unknown.alternatives(Operational), Operational);
        assert_eq!(Operational.alternatives(SemanticRejection), Operational);
    }
}
