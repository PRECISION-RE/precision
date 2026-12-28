/// The runtime symbol that a function references belongs to no scope-table layout this model decodes.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unsupported SEH runtime symbol {symbol:?}")]
pub struct UnsupportedSehRuntime {
    /// Lossy text of the raw runtime symbol name.
    pub symbol: String,
}
