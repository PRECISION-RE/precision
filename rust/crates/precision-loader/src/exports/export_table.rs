use super::exported_symbol::ExportedSymbol;

/// The symbols an image exports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportTable {
    module_name: String,
    ordinal_base: u32,
    symbols: Vec<ExportedSymbol>,
}

#[bon::bon]
impl ExportTable {
    /// The table of the module `module_name`, whose first ordinal is `ordinal_base`.
    #[must_use]
    #[builder(finish_fn = build)]
    pub const fn new(module_name: String, ordinal_base: u32, symbols: Vec<ExportedSymbol>) -> Self {
        Self {
            module_name,
            ordinal_base,
            symbols,
        }
    }

    /// Name the image gives itself.
    #[must_use]
    pub fn module_name(&self) -> &str {
        &self.module_name
    }

    /// Ordinal of the first entry of the export address table.
    #[must_use]
    pub const fn ordinal_base(&self) -> u32 {
        self.ordinal_base
    }

    /// The symbols, in the order of the export address table.
    #[must_use]
    pub fn symbols(&self) -> &[ExportedSymbol] {
        &self.symbols
    }
}
