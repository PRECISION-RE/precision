/// Exact refusal of an SEH3 scope table, in the table's own coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Seh3ScopeError {
    /// The table is not a whole number of records.
    #[error("SEH3 scope table of {bytes} bytes is not a whole number of records")]
    Size {
        /// Complete byte length of the table.
        bytes: u64,
    },
    /// The table holds more records than an index can name.
    #[error("SEH3 scope table of {bytes} bytes holds more records than an index can name")]
    RecordCount {
        /// Complete byte length of the table.
        bytes: u64,
    },
    /// A negative previous level other than the SEH3 terminal.
    #[error("SEH3 scope record {index} has the wrong terminal level {level}")]
    WrongTerminal {
        /// Record index within its table.
        index: u32,
        /// Exact encoded negative level.
        level: i32,
    },
    /// An enclosing level that is not an earlier record of the same table.
    #[error("SEH3 scope record {index} encloses record {enclosing}, which is not earlier")]
    EnclosingOrder {
        /// Record index within its table.
        index: u32,
        /// Encoded parent index.
        enclosing: u32,
    },
}
