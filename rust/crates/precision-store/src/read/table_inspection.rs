/// Actual state of one table, observed without creating it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableInspection {
    /// No table of this name exists.
    Missing,
    /// The table exists and holds no entry.
    Empty,
    /// The table exists and holds at least one entry.
    Populated,
    /// A table of this name exists with another kind or other key and value types.
    Mismatched,
}
