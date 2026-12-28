/// The row counts the namespace headers of one family account for in its item and index tables.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct AccountedRows {
    /// Item rows of every kind, which the item table must hold exactly.
    pub(super) items: u64,
    /// Claim rows, which the owner and element index tables must each hold exactly.
    pub(super) claims: u64,
    /// Original control and production key/value bytes owned by routed namespaces.
    pub(super) metadata_bytes: u64,
}
