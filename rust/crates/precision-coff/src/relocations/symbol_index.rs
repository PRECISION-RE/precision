use object::{LittleEndian, SymbolIndex};

/// The raw table index a relocation names, saturated to an index no table holds when it exceeds the platform width.
pub(crate) fn relocation_symbol(raw: &object::pe::ImageRelocation) -> SymbolIndex {
    SymbolIndex(usize::try_from(raw.symbol_table_index.get(LittleEndian)).unwrap_or(usize::MAX))
}
