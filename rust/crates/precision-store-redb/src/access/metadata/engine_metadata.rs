use precision_store::{StoreError, TableKind, TableMetadata, TableMetadataSource, TableName};

use crate::access::backend;

/// Backend guard framing adapted without decoding an owned identity.
pub(crate) struct EngineMetadata<'metadata>(redb::RawTableMetadata<'metadata>);

impl<'metadata> EngineMetadata<'metadata> {
    pub(crate) const fn new(raw: redb::RawTableMetadata<'metadata>) -> Self {
        Self(raw)
    }
}

impl TableMetadataSource for EngineMetadata<'_> {
    fn name_bytes(&self) -> &[u8] {
        self.0.name_bytes()
    }

    fn definition_length(&self) -> usize {
        self.0.definition_bytes().len()
    }

    fn validate(&self) -> Result<TableMetadata<'_>, StoreError> {
        let validated = self.0.validate().map_err(backend)?;
        Ok(TableMetadata {
            name: TableName::new(validated.name())?,
            kind: match validated.kind() {
                redb::TableKind::Normal => TableKind::Normal,
                redb::TableKind::Multimap => TableKind::Multimap,
            },
            entries: validated.len(),
            key_type: validated.key_type_bytes(),
            value_type: validated.value_type_bytes(),
        })
    }
}
