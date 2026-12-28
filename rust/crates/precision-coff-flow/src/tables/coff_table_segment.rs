use object::SectionIndex;
use precision_coff::CoffSectionOffset;

use super::constants::TABLE_ENTRY_BYTES;
use super::{CoffTableEndKind, CoffTableStartKind};

/// One dispatch table of a section: absolute address fields from `start` up to `end`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, bon::Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct CoffTableSegment {
    /// Original one-based section that holds the table.
    pub section: SectionIndex,
    /// Section-relative field that the dispatch addressed, which lies inside the segment.
    pub anchor: CoffSectionOffset,
    /// Section-relative offset of the first table entry.
    pub start: CoffSectionOffset,
    /// Section-relative offset just past the last table entry.
    pub end: CoffSectionOffset,
    /// Evaluation that placed the anchor.
    pub start_kind: CoffTableStartKind,
    /// Boundary that ends the segment.
    pub end_kind: CoffTableEndKind,
    /// Whether the section that holds the table carries the executable characteristic.
    pub executable: bool,
}

impl CoffTableSegment {
    /// Number of four-byte entries the segment holds.
    #[must_use]
    pub fn entry_count(&self) -> u32 {
        self.end.get().saturating_sub(self.start.get()) / TABLE_ENTRY_BYTES
    }

    /// Whether the index values from zero up to `count` all address fields inside the segment.
    #[must_use]
    pub fn admits_index_count(&self, count: u64) -> bool {
        let entry_bytes = u64::from(TABLE_ENTRY_BYTES);
        u64::from(self.anchor.get())
            .checked_add(count.saturating_mul(entry_bytes))
            .is_some_and(|reach| reach <= u64::from(self.end.get()))
    }

    /// Whether the negated index values from zero down to minus `count - 1` all address fields inside the segment.
    #[must_use]
    pub fn admits_negated_count(&self, count: u64) -> bool {
        let entry_bytes = u64::from(TABLE_ENTRY_BYTES);
        let Some(span) = count
            .checked_sub(1)
            .and_then(|last| last.checked_mul(entry_bytes))
        else {
            return false;
        };
        u64::from(self.anchor.get())
            .checked_sub(span)
            .is_some_and(|lowest| lowest >= u64::from(self.start.get()))
            && self.anchor.get() < self.end.get()
    }

    /// The segment is cut at the typed index range of its dispatch.
    ///
    /// The index values from the anchor admit `count` entries, so the segment ends after the last admitted one.
    #[must_use]
    pub(crate) fn bounded_by_range(self, count: u64) -> Self {
        let bounded = u64::from(self.anchor.get())
            .saturating_add(count.saturating_mul(u64::from(TABLE_ENTRY_BYTES)));
        if bounded >= u64::from(self.end.get()) {
            return self;
        }
        Self {
            end: CoffSectionOffset::new(u32::try_from(bounded).unwrap_or(u32::MAX)),
            end_kind: CoffTableEndKind::RangeBound,
            ..self
        }
    }

    /// Section-relative offsets of the entry fields, in table order.
    pub fn entry_offsets(&self) -> impl Iterator<Item = CoffSectionOffset> {
        (self.start.get()..self.end.get())
            .step_by(usize::try_from(TABLE_ENTRY_BYTES).unwrap_or(usize::MAX))
            .map(CoffSectionOffset::new)
    }
}
