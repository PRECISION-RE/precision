use precision_binary_model::BitCount;

use super::StoragePiece;

/// One intersection of two canonical storage mappings.
pub(super) struct StorageOverlap {
    pub(super) later: StoragePiece,
    pub(super) size: BitCount,
    pub(super) compatible: bool,
}
