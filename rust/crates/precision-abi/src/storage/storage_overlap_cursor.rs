use std::iter::Peekable;

use nonempty::Iter;
use precision_binary_model::BitCount;

use super::{StoragePiece, storage_overlap::StorageOverlap};

/// Ordered intersection of two canonical storage-piece sequences.
pub(super) struct StorageOverlapCursor<'a> {
    first: Peekable<Iter<'a, StoragePiece>>,
    second: Peekable<Iter<'a, StoragePiece>>,
}

impl<'a> StorageOverlapCursor<'a> {
    pub(super) fn new(first: Iter<'a, StoragePiece>, second: Iter<'a, StoragePiece>) -> Self {
        Self {
            first: first.peekable(),
            second: second.peekable(),
        }
    }

    pub(super) fn next_checked<E>(
        &mut self,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Option<StorageOverlap>, E> {
        while let (Some(&left), Some(&right)) = (self.first.peek(), self.second.peek()) {
            checkpoint()?;
            let left_end = left.value_offset().get() + left.location().size().get();
            let right_end = right.value_offset().get() + right.location().size().get();
            let begin = left.value_offset().get().max(right.value_offset().get());
            let end = left_end.min(right_end);
            if left_end <= right_end {
                self.first.next();
            }
            if right_end <= left_end {
                self.second.next();
            }
            if begin >= end {
                continue;
            }
            let (left_space, left_position, _) = left.location().physical_range();
            let (right_space, right_position, _) = right.location().physical_range();
            let compatible = left_space == right_space
                && left_position - i128::from(left.value_offset().get())
                    == right_position - i128::from(right.value_offset().get());
            let later = if left.value_offset() >= right.value_offset() {
                *left
            } else {
                *right
            };
            return Ok(Some(StorageOverlap {
                later,
                size: BitCount::new(end - begin),
                compatible,
            }));
        }
        Ok(None)
    }
}
