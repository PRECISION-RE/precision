use crate::{ConflictMember, FactKind, SourceClass};
use thiserror::Error;

/// Rejection of an explicit human supersession assertion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ClaimDecisionError {
    /// Original qualified evidence is structurally inconsistent.
    #[error("resolution examined analysis is inconsistent")]
    Analysis(#[from] crate::ExaminedAnalysisError),
    /// No examined assertion is named.
    #[error("a resolution decision requires at least one predecessor claim")]
    EmptyPredecessors,
    /// An automatic source attempts to supersede human decisions.
    #[error("resolution decisions require human source, found {found:?}")]
    RequiresHuman {
        /// Supplied source class.
        found: SourceClass,
    },
    /// The value only records evidence or an accumulating comment.
    #[error("{kind:?} assertion cannot carry resolution precedence")]
    NonDecisionValue {
        /// Supplied fact kind.
        kind: FactKind,
    },
    /// A member belongs to another assertion family.
    #[error("{member:?} does not belong to {kind:?}")]
    MemberKindMismatch {
        /// Supplied assertion family.
        kind: FactKind,
        /// Unrelated disputed member.
        member: ConflictMember,
    },
    /// The assertion says nothing about the examined membership.
    #[error("the resolution assertion does not decide {member:?}")]
    MemberNotAsserted {
        /// Examined membership absent from the assertion.
        member: ConflictMember,
    },
}
