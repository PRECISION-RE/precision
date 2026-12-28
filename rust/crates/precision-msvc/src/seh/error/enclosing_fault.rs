/// Why an enclosing level does not name an earlier record of its table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EnclosingFault {
    /// A negative level that is not the layout's terminal.
    #[error("enclosing level {0} is negative and not the terminal")]
    Negative(i32),
    /// A level that is not an earlier record index.
    #[error("enclosing level names record {enclosing}, which is not earlier")]
    NotEarlier {
        /// Encoded parent index.
        enclosing: u32,
    },
}
