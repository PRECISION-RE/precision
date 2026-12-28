/// Whole-source validation or one retained-offset value traversal.
#[derive(Debug, Clone, Copy)]
pub enum SourceMode {
    /// Requires EOF after trailing JSON whitespace.
    Document,
    /// Stops immediately after one complete value without consuming a sibling.
    Subvalue {
        /// Absolute starting offset in the complete borrowed source.
        offset: usize,
    },
}
