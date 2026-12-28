/// How an imported symbol is named in the exporting module.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ImportKind {
    /// By name, with the hint of the position the name probably has in the export table.
    ByName {
        /// Position hint.
        hint: u16,
        /// Name of the symbol.
        name: String,
    },
    /// By ordinal.
    ByOrdinal(u16),
}
