use dataview::Pod;
use precision_binary_model::VirtualAddress;
use precision_pass_host::PassBudget;

use super::declared_structure_refusal;
use crate::MsvcMetadataError;
use crate::error::FuncInfoRecordError;

/// Positional reads of `FuncInfo` records and of the table pointers they hold, independent of their source.
///
/// The header and map decoders depend on this trait, so the image and a relocated COFF section decode the same records.
/// A table pointer is the address that a pointer field names as a table of records.
pub(crate) trait RecordSource {
    /// One unaligned little-endian record at `address`.
    fn read<T: Pod>(&self, address: VirtualAddress) -> Result<T, MsvcMetadataError>;

    /// The exact `length` bytes at `address`, with no zero fill.
    fn span(&self, address: VirtualAddress, length: usize) -> Result<&[u8], MsvcMetadataError>;

    /// One little-endian 32-bit word at `address`.
    fn word(&self, address: VirtualAddress) -> Result<u32, MsvcMetadataError> {
        self.read::<u32>(address).map(u32::from_le)
    }

    /// The table that the pointer field at `field` names; a null pointer names no table.
    ///
    /// # Errors
    /// The field is not readable from this source.
    fn table(&self, field: VirtualAddress) -> Result<Option<VirtualAddress>, MsvcMetadataError> {
        self.word(field)
            .map(|value| (value != 0).then_some(VirtualAddress::new(u64::from(value))))
    }

    /// Whether the pointer field names code outside the table of this source, which no table can then be read from.
    ///
    /// # Errors
    /// The field is not readable from this source.
    fn names_remote_code(&self, _field: VirtualAddress) -> Result<bool, MsvcMetadataError> {
        Ok(false)
    }

    /// The bytes of `count` records of `T` at `address`, bounded by the declared-structure limit.
    ///
    /// # Errors
    /// The declared size exceeds the bound, which refuses this array only.
    /// The span is not readable, or the pass stopped.
    fn array_bytes<T: Pod>(
        &self,
        address: VirtualAddress,
        count: u32,
        budget: &PassBudget<'_>,
    ) -> Result<&[u8], FuncInfoRecordError> {
        let length = u64::from(count).saturating_mul(size_of::<T>() as u64);
        if let Some(cause) = declared_structure_refusal(budget, address, length)? {
            return Err(FuncInfoRecordError::Metadata(cause));
        }
        Ok(self.span(address, usize::try_from(length).unwrap_or(usize::MAX))?)
    }
}
