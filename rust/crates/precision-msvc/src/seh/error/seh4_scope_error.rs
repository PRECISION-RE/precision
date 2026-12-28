/// Exact refusal of an SEH4 scope table, in the table's own coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Seh4ScopeError {
    /// The table is shorter than its cookie header.
    #[error("SEH4 scope table of {bytes} bytes is shorter than its header")]
    Header {
        /// Complete byte length of the table.
        bytes: u64,
    },
    /// The bytes after the header are not a whole number of records.
    #[error("SEH4 scope table of {bytes} bytes has records that are not whole")]
    Size {
        /// Complete byte length of the table.
        bytes: u64,
    },
    /// The table holds more records than an index can name.
    #[error("SEH4 scope table of {bytes} bytes holds {count} records, more than an index can name")]
    RecordCount {
        /// Record count of the table, which exceeds the index range.
        count: u64,
        /// Complete byte length of the table.
        bytes: u64,
    },
    /// A negative previous level other than the SEH4 terminal.
    #[error("SEH4 scope record {index} has the wrong terminal level {level}")]
    WrongTerminal {
        /// Record index within its table.
        index: u32,
        /// Exact encoded negative level.
        level: i32,
    },
    /// An enclosing level that is not an earlier record of the same table.
    #[error("SEH4 scope record {index} encloses record {enclosing}, which is not earlier")]
    EnclosingOrder {
        /// Record index within its table.
        index: u32,
        /// Encoded parent index.
        enclosing: u32,
    },
}
