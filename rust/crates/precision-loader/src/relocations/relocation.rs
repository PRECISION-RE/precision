use precision_binary_model::VirtualAddress;

use super::relocation_kind::RelocationKind;

/// A place of the image the loader adjusts when it cannot load the image at its preferred base.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Relocation {
    address: VirtualAddress,
    kind: RelocationKind,
}

#[bon::bon]
impl Relocation {
    /// The relocation of `kind` at `address`.
    #[must_use]
    #[builder(const, finish_fn = build)]
    pub const fn new(address: VirtualAddress, kind: RelocationKind) -> Self {
        Self { address, kind }
    }

    /// Address of the field to adjust, in the loaded image.
    #[must_use]
    pub const fn address(self) -> VirtualAddress {
        self.address
    }

    /// How the field is adjusted.
    #[must_use]
    pub const fn kind(self) -> RelocationKind {
        self.kind
    }
}
