/// Kind of an item row below one namespace, in key order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RowKind {
    /// Claim rows, keyed by `ClaimId`.
    Claim,
    /// Read observations, keyed by ordinal.
    Read,
    /// Native instruction references, keyed by ordinal.
    Reference,
    /// Return read addresses, keyed by ordinal.
    ReturnRead,
    /// Return queries, keyed by ordinal.
    ReturnQuery,
    /// Typed per-instruction refusals, keyed by ordinal.
    Refusal,
}

impl RowKind {
    /// Fixed item suffix width, excluding namespace, production identity and kind.
    pub(crate) const fn item_width(self) -> usize {
        match self {
            Self::Claim => super::keys::NAMESPACE_KEY_LEN,
            Self::Read | Self::Reference | Self::ReturnRead | Self::ReturnQuery | Self::Refusal => {
                std::mem::size_of::<u64>()
            }
        }
    }

    /// One-byte tag of the kind in item keys.
    pub(crate) const fn tag(self) -> u8 {
        match self {
            Self::Claim => 1,
            Self::Read => 2,
            Self::Reference => 3,
            Self::ReturnRead => 4,
            Self::ReturnQuery => 5,
            Self::Refusal => 6,
        }
    }
}

impl RowKind {
    /// Kind named by a key tag, `None` for a tag no kind owns.
    pub(crate) const fn from_tag(tag: u8) -> Option<Self> {
        match tag {
            1 => Some(Self::Claim),
            2 => Some(Self::Read),
            3 => Some(Self::Reference),
            4 => Some(Self::ReturnRead),
            5 => Some(Self::ReturnQuery),
            6 => Some(Self::Refusal),
            _ => None,
        }
    }
}
