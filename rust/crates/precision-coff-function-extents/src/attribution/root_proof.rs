use crate::{CoffExtentVerdict, CoffWitnessRelation};

/// The verdict of one declared root with the walk relations its witness lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RootProof {
    /// Qualified body, or every cause that refuses it.
    pub(super) verdict: CoffExtentVerdict,
    /// Cross-root entries, call relations and table fields of the walks behind the verdict.
    pub(super) relations: Vec<CoffWitnessRelation>,
}

impl RootProof {
    /// A proof that no walk backs, such as a nested or unbacked root.
    pub(super) fn without_walks(verdict: CoffExtentVerdict) -> Self {
        Self {
            verdict,
            relations: Vec::new(),
        }
    }
}
