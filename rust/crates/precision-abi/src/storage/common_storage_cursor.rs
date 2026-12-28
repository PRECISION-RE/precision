use nonempty::Iter;

use super::{StoragePiece, storage_overlap_cursor::StorageOverlapCursor};

/// Canonical compatible storage shared by two ordered piece sequences.
pub(super) struct CommonStorageCursor<'a> {
    overlaps: StorageOverlapCursor<'a>,
    pending: Option<StoragePiece>,
}

impl<'a> CommonStorageCursor<'a> {
    pub(super) fn new(first: Iter<'a, StoragePiece>, second: Iter<'a, StoragePiece>) -> Self {
        Self {
            overlaps: StorageOverlapCursor::new(first, second),
            pending: None,
        }
    }

    pub(super) fn next_checked<E>(
        &mut self,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Option<StoragePiece>, E> {
        while let Some(overlap) = self.overlaps.next_checked(checkpoint)? {
            if !overlap.compatible {
                continue;
            }
            let piece = StoragePiece::builder()
                .value_offset(overlap.later.value_offset())
                .location(overlap.later.location().prefix(overlap.size))
                .build();
            if let Some(previous) = self.pending.take() {
                if let Some(joined) = previous.joined(piece) {
                    self.pending = Some(joined);
                } else {
                    self.pending = Some(piece);
                    return Ok(Some(previous));
                }
            } else {
                self.pending = Some(piece);
            }
        }
        Ok(self.pending.take())
    }
}
