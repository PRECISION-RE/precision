use crate::ConflictMember;

/// Decision presence and its optional disputed member.
#[derive(Clone, Copy)]
pub(super) enum DecisionFacts {
    /// Content carries no decision.
    Absent,
    /// Content carries a decision, optionally naming one disputed member.
    Present(Option<ConflictMember>),
}

impl DecisionFacts {
    /// Disputed member when one is declared by a present decision.
    pub(super) const fn member(self) -> Option<ConflictMember> {
        match self {
            Self::Absent => None,
            Self::Present(member) => member,
        }
    }
}
