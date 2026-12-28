use super::TableKind;
use crate::TableName;

/// Validated metadata whose identity and opaque type descriptions remain borrowed.
#[derive(Debug, Clone, Copy)]
pub struct TableMetadata<'metadata> {
    /// Validated table identity.
    pub name: TableName<'metadata>,
    /// Physical engine table kind.
    pub kind: TableKind,
    /// Number of stored entries.
    pub entries: u64,
    /// Opaque engine key type identity including its classification.
    pub key_type: &'metadata [u8],
    /// Opaque engine value type identity including its classification.
    pub value_type: &'metadata [u8],
}
