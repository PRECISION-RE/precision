/// One write a program asked of a recording store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum StoreWrite {
    /// A write transaction was asked for.
    Acquired,
    /// An entry was set in the table.
    Put(String),
    /// An entry was removed from the table.
    Delete(String),
    /// The table was removed.
    Drop(String),
    /// A durable journal entry was reflected in the project tree.
    Materialized,
    /// The transaction was committed.
    Commit,
}
