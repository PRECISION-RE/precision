use std::collections::{BTreeMap, BTreeSet};

use object::SectionIndex;
use precision_coff::CoffRelocationRecord;

use super::CoffTableSegment;
use super::constants::TABLE_ENTRY_BYTES;

/// Absolute address fields, four-byte foreign fields and defined labels of one section.
///
/// Read from relocation records and symbols before any walk, so every root sees the same layout.
/// Each absolute field keeps its own DIR32 record, so an entry slot always carries its record.
#[derive(Debug, Clone)]
pub struct CoffTableLayout<'data> {
    /// Original one-based section that the layout describes.
    pub(super) section: SectionIndex,
    /// Original backed byte length of the section.
    pub(super) size: u64,
    /// The DIR32 record of every same-section four-byte DIR32 field, keyed by its section offset.
    pub(super) absolute_fields: BTreeMap<u32, CoffRelocationRecord<'data>>,
    /// Section offsets of four-byte fields whose relocation is another type.
    pub(super) foreign_fields: BTreeSet<u32>,
    /// Section offsets of defined symbols, excluding the section definition.
    pub(super) labels: BTreeSet<u32>,
    /// Whether the section carries the executable characteristic.
    pub(super) executable: bool,
}

impl<'data> CoffTableLayout<'data> {
    /// The layout from its evidence; the caller supplies every set in section order.
    #[must_use]
    pub(crate) fn new(
        section: SectionIndex,
        size: u64,
        executable: bool,
        absolute_fields: BTreeMap<u32, CoffRelocationRecord<'data>>,
        foreign_fields: BTreeSet<u32>,
        labels: BTreeSet<u32>,
    ) -> Self {
        Self {
            section,
            size,
            absolute_fields,
            foreign_fields,
            labels,
            executable,
        }
    }

    /// The DIR32 records of the entry slots of `segment`, in table order.
    ///
    /// Every slot of a segment is an absolute field of its run, so the slots are the records themselves.
    #[must_use]
    pub fn entry_records(&self, segment: &CoffTableSegment) -> Vec<CoffRelocationRecord<'data>> {
        let start = segment.start.get();
        self.absolute_fields
            .range(start..segment.end.get())
            .filter(|(offset, _)| (**offset - start).is_multiple_of(TABLE_ENTRY_BYTES))
            .map(|(_, record)| *record)
            .collect()
    }
}
