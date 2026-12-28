use dataview::{DataView, Pod};
use precision_binary_model::VirtualAddress;

use super::RecordSource;
use crate::MsvcMetadataError;

/// Exact bytes at consecutive positions from a base, read as `FuncInfo` records.
///
/// The position of a byte is `base` plus its index, so a section-relative offset is read with base zero.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SliceSource<'bytes> {
    base: u64,
    bytes: &'bytes [u8],
}

impl<'bytes> SliceSource<'bytes> {
    /// The bytes that start at `base`.
    pub(crate) const fn new(base: u64, bytes: &'bytes [u8]) -> Self {
        Self { base, bytes }
    }
}

impl RecordSource for SliceSource<'_> {
    fn read<T: Pod>(&self, address: VirtualAddress) -> Result<T, MsvcMetadataError> {
        let bytes = self.span(address, size_of::<T>())?;
        DataView::from(bytes)
            .try_read(0)
            .ok_or(MsvcMetadataError::Unmapped {
                address,
                bytes: size_of::<T>(),
            })
    }

    fn span(&self, address: VirtualAddress, length: usize) -> Result<&[u8], MsvcMetadataError> {
        address
            .get()
            .checked_sub(self.base)
            .and_then(|offset| usize::try_from(offset).ok())
            .and_then(|offset| self.bytes.get(offset..))
            .and_then(|rest| rest.get(..length))
            .ok_or(MsvcMetadataError::Unmapped {
                address,
                bytes: length,
            })
    }
}
