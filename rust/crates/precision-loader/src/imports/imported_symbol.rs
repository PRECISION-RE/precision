use precision_binary_model::VirtualAddress;

use super::import_kind::ImportKind;

/// A symbol an image imports, and the slot of its import address table the loader fills with the address.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ImportedSymbol {
    kind: ImportKind,
    slot: VirtualAddress,
}

#[bon::bon]
impl ImportedSymbol {
    /// The symbol `kind` whose address the loader writes at `slot`.
    #[must_use]
    #[builder(finish_fn = build)]
    pub const fn new(kind: ImportKind, slot: VirtualAddress) -> Self {
        Self { kind, slot }
    }

    /// How the symbol is named.
    #[must_use]
    pub const fn kind(&self) -> &ImportKind {
        &self.kind
    }

    /// Address of the import address table slot of the symbol in the loaded image.
    #[must_use]
    pub const fn slot(&self) -> VirtualAddress {
        self.slot
    }
}
