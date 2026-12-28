/// Exact refusal of one SEH4 scope record, in its table's coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Seh4RecordError {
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
