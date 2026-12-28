/// Original inline name or string-table reference; bytes remain undecoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoffNameOrigin {
    /// Name contained in the primary symbol record.
    Inline,
    /// Name referenced through the original string table.
    StringTable {
        /// Original offset relative to the start of that table.
        offset: u32,
    },
}
