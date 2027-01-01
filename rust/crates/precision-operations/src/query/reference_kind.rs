use precision_claims::CrossReferenceKind;

/// How a source reaches what it refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReferenceKind {
    /// Near call to an encoded destination.
    Call,
    /// Unconditional jump to another established entry.
    TailCall,
    /// Branch to an encoded destination.
    Branch,
    /// Destination read from an indexed table whose index is bounded, or stated as a switch target.
    SwitchCase,
    /// Call through an absolute pointer slot.
    CallThroughSlot,
    /// Jump through an absolute pointer slot.
    JumpThroughSlot,
    /// Call whose destination the report does not know.
    UnresolvedCall,
    /// Jump whose destination the report does not know.
    UnresolvedJump,
    /// Far or uninterpreted transfer whose destination the report does not know.
    UnresolvedTransfer,
    /// Absolute memory operand.
    DataMemory,
    /// Immediate that holds a mapped address, with no proven pointer semantics.
    DataImmediate,
    /// Method pointer held in a slot of a recovered virtual table; the source is the slot.
    TableSlot,
    /// Jump asserted by a claim alone.
    Jump,
    /// Data reference asserted by a claim alone.
    Data,
}

impl ReferenceKind {
    /// The relation the reference asserts between its source and its destination.
    #[must_use]
    pub const fn relation(self) -> CrossReferenceKind {
        match self {
            Self::Call | Self::CallThroughSlot | Self::UnresolvedCall => CrossReferenceKind::Call,
            Self::TailCall
            | Self::Branch
            | Self::SwitchCase
            | Self::JumpThroughSlot
            | Self::UnresolvedJump
            | Self::UnresolvedTransfer
            | Self::Jump => CrossReferenceKind::Jump,
            Self::DataMemory | Self::DataImmediate | Self::TableSlot | Self::Data => {
                CrossReferenceKind::Data
            }
        }
    }

    /// The kind of a reference only a claim asserts.
    pub(super) const fn claimed(relation: CrossReferenceKind) -> Self {
        match relation {
            CrossReferenceKind::Call => Self::Call,
            CrossReferenceKind::Jump => Self::Jump,
            CrossReferenceKind::Data => Self::Data,
        }
    }
}
