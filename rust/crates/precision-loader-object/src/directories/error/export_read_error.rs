/// An export-table index or formatted ordinal cannot fit its admitted buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(in crate::directories) enum ExportReadError {
    #[error("export name index {index} is outside {addresses} addresses")]
    NameIndexOutside { index: u16, addresses: usize },
    #[error("export ordinal length {length} exceeds buffer capacity {capacity}")]
    OrdinalBufferLength { length: usize, capacity: usize },
}
