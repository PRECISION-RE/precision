use super::imported_symbol::ImportedSymbol;
use precision_binary_model::{AddressRange, VirtualAddress};

/// A module an image imports from, with the symbols it takes from it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ImportedModule {
    name: String,
    symbols: Vec<ImportedSymbol>,
    descriptor_range: Option<AddressRange<VirtualAddress>>,
}

#[bon::bon]
impl ImportedModule {
    /// The module `name` and the `symbols` imported from it, in the order of the import table.
    #[must_use]
    #[builder(finish_fn = build)]
    pub const fn new(
        name: String,
        symbols: Vec<ImportedSymbol>,
        descriptor_range: Option<AddressRange<VirtualAddress>>,
    ) -> Self {
        Self {
            name,
            symbols,
            descriptor_range,
        }
    }

    /// Name of the module as the image spells it.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The symbols imported from the module.
    #[must_use]
    pub fn symbols(&self) -> &[ImportedSymbol] {
        &self.symbols
    }

    /// Parsed descriptor bytes; absent when the provider supplies no extent.
    #[must_use]
    pub const fn descriptor_range(&self) -> Option<AddressRange<VirtualAddress>> {
        self.descriptor_range
    }
}
