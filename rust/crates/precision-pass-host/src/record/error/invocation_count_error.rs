use thiserror::Error;

/// Refusal of invalid or unrepresentable outstanding invocation accounting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum InvocationCountError {
    /// Stored outstanding protection has no invocation.
    #[error("an outstanding invocation count cannot be empty")]
    Empty,
    /// Beginning another invocation exceeds the representable count.
    #[error("outstanding invocation count {current} cannot be incremented")]
    Overflow {
        /// Outstanding invocations before the refused increment.
        current: u64,
    },
}
