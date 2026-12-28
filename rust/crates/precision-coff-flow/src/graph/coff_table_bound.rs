/// How far the index of a dispatch reaches into its table segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoffTableBound {
    /// The predecessor path admits the index values from zero up to `count`, each an entry of the table.
    Range {
        /// Number of admitted index values.
        count: u64,
    },
    /// The predecessor path negates the index of a range that admits `count` values.
    ///
    /// The values run from zero down to minus `count - 1`.
    /// The entries of the table are the ones at and below the anchor.
    NegatedRange {
        /// Number of admitted index values.
        count: u64,
    },
    /// No typed index range is derived, so only the relocation evidence bounds the table.
    RelocationBoundedOnly,
}
