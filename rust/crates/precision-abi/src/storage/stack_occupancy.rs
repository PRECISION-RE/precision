//! Entry-stack occupancy of one value: the set of stack pieces, whose overlap is checked once it is complete.
//!
//! Stack retention grows with the value's pieces. An owned value's pieces are already admitted by its caller, so the
//! set grows without a charge. A streamed value reserves each growth through its pass context before the set grows.

use std::ops::ControlFlow;

use precision_wire_model::{ScratchGrant, SourceContext};

use super::StorageLocation;
use super::validation_buffer::ValidationBuffer;
use super::value_storage::ValueStorageSourceError;

/// One stack piece: its physical range in bits, and the location that names it in an error.
pub(super) type StackEntry = (i128, i128, StorageLocation);

/// The entry-stack pieces of one value, with the grant that charges their current capacity.
#[derive(Debug)]
pub(super) struct StackOccupancy<'account> {
    buffer: ValidationBuffer<'account, StackEntry>,
}

impl Default for StackOccupancy<'_> {
    fn default() -> Self {
        Self {
            buffer: ValidationBuffer::new(),
        }
    }
}

impl<'account> StackOccupancy<'account> {
    /// Adds an owned piece, whose retention its admitted input already accounts for.
    pub(super) fn push(&mut self, entry: StackEntry) {
        self.buffer.entries.push(entry);
    }

    /// Adds a piece of a charged pass: the grown capacity is reserved before the set grows.
    ///
    /// # Errors
    /// The selected workspace or allocation failure.
    pub(super) fn push_charged(
        &mut self,
        context: &SourceContext<'account>,
        entry: StackEntry,
        report: impl FnOnce(ValueStorageSourceError) -> Result<ControlFlow<()>, ValueStorageSourceError>,
    ) -> Result<ControlFlow<()>, ValueStorageSourceError> {
        self.buffer.push_charged(context, entry, report)
    }

    pub(super) fn admit_comparison(
        &self,
        context: &SourceContext<'account>,
    ) -> Result<ControlFlow<(), Option<ScratchGrant<'account>>>, ValueStorageSourceError> {
        if self.buffer.entries.len() < 2 {
            return Ok(ControlFlow::Continue(None));
        }
        Ok(ValidationBuffer::<StackEntry>::admit_sort(context)?.map_continue(Some))
    }

    /// The first overlapping pair of physical ranges in start order, the earlier named first.
    pub(super) fn first_overlap(&mut self) -> Option<(StorageLocation, StorageLocation)> {
        self.buffer.entries.sort_unstable();
        self.buffer.entries.windows(2).find_map(|pair| match pair {
            [first, second] if second.0 < first.1 => Some((first.2, second.2)),
            _ => None,
        })
    }

    /// Finds the first overlap while the original source operation remains live.
    pub(super) fn first_overlap_charged(
        &mut self,
        context: &SourceContext<'_>,
    ) -> Result<ControlFlow<(), Option<(StorageLocation, StorageLocation)>>, ValueStorageSourceError>
    {
        let entries = &mut self.buffer.entries;
        if ValidationBuffer::sort_charged(context, entries)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        for pair in entries.windows(2) {
            if context
                .checkpoint()
                .map_err(ValueStorageSourceError::Projection)?
                .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            if let [first, second] = pair
                && second.0 < first.1
            {
                return Ok(ControlFlow::Continue(Some((first.2, second.2))));
            }
        }
        Ok(ControlFlow::Continue(None))
    }
}
