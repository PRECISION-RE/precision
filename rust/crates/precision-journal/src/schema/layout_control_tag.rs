/// Representation tag of the store layout control: the schema-owned identity of the layout the control states.
///
/// A tag names one encoding of the control, so an encoding change that keeps its tag fails the golden-bytes test.
///
/// The tag identifies every governed derived row, including logical controls, production envelopes, stored observations
/// and their source keys and indexes. A change of one of those rows that is not additive replaces the tag in the same
/// commit: a store under the replaced tag is refused as an unknown tag, kind `layout-control`, with every byte
/// unchanged, and the operator's lift is its only remedy. A byte value once used is never used again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LayoutControlTag {
    /// Logical observed/confirmed controls and complete immutable namespace production editions in each family.
    FamilyLayoutImmutableNamespaceEditions,
}

impl LayoutControlTag {
    /// The persisted byte of this tag.
    ///
    /// Byte 1 named the representation whose headers counted the retained memory in the identity encoding of their
    /// rows, including headers without a `memory` member. Byte 2 named mutable namespace headers whose memory was
    /// measured from stored item values. Both are retired and never reused.
    pub(crate) const fn byte(self) -> u8 {
        match self {
            Self::FamilyLayoutImmutableNamespaceEditions => 3,
        }
    }

    /// The tag a persisted byte names, `None` for a byte this build does not read.
    pub(crate) const fn from_byte(byte: u8) -> Option<Self> {
        match byte {
            3 => Some(Self::FamilyLayoutImmutableNamespaceEditions),
            _ => None,
        }
    }
}
