use precision_binary_model::{StageAddress, StageRange};
use precision_wire_model::SourcePosition;

use crate::{FactKind, ReferenceAssertion, ReturnBehavior, SetExtent};

use super::native_sequence::StoredNativeSequence;

/// A typed fact value borrowed from the checked immutable stored declaration.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub enum StoredNativeValue<'source> {
    /// Exact return behavior.
    Return(ReturnBehavior),
    /// Exact reference and asserted membership.
    Reference(ReferenceAssertion),
    /// Canonical unescaped comment text and its original source position.
    PlainComment(SourcePosition, &'source str),
    /// Call targets and their extent.
    CallTargets(SetExtent, StoredNativeSequence<'source, StageAddress>),
    /// Switch targets and their extent.
    SwitchTargets(SetExtent, StoredNativeSequence<'source, StageAddress>),
    /// Ranges of the checked function body.
    Body(StoredNativeSequence<'source, StageRange>),
}

impl StoredNativeValue<'_> {
    pub(super) const fn kind(&self) -> FactKind {
        match self {
            Self::Return(_) => FactKind::NoReturn,
            Self::Reference(_) => FactKind::CrossReferences,
            Self::PlainComment(..) => FactKind::Comment,
            Self::CallTargets(..) => FactKind::CallTargets,
            Self::SwitchTargets(..) => FactKind::SwitchTargets,
            Self::Body(_) => FactKind::FunctionBoundaries,
        }
    }
}
