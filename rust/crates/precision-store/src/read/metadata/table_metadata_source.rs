use super::TableMetadata;
use crate::StoreError;

/// Guard-held metadata framing available before validation or owned diagnostics.
///
/// Callers admit the raw name and complete definition lengths before validating.
/// Opaque definition framing belongs to the backend and is never parsed by callers.
pub trait TableMetadataSource {
    /// Borrowed raw identity bytes, including malformed UTF-8.
    fn name_bytes(&self) -> &[u8];

    /// Complete engine definition length available for admission.
    fn definition_length(&self) -> usize;

    /// Validates framing and text without allocating stored names or type identities.
    ///
    /// # Errors
    /// Returns the typed source-preserving backend or identity failure.
    fn validate(&self) -> Result<TableMetadata<'_>, StoreError>;
}
