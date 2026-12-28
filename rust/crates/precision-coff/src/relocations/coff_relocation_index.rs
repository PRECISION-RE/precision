use std::collections::BTreeMap;

use super::{CoffRelocationField, CoffRelocationRecord};

/// Original relocations of one section keyed by field start, duplicates retained in table order.
///
/// Architectural padding is not indexed, because it writes no field.
#[derive(Debug, Clone)]
pub struct CoffRelocationIndex<'data> {
    entries: BTreeMap<u64, Vec<CoffRelocationRecord<'data>>>,
    widest: u64,
}

impl<'data> CoffRelocationIndex<'data> {
    /// The index of the records, keyed by the section offset of each field start.
    #[must_use]
    pub fn new(records: &[CoffRelocationRecord<'data>]) -> Self {
        let mut entries = BTreeMap::<u64, Vec<CoffRelocationRecord<'data>>>::new();
        let mut widest = 0;
        for &record in records {
            if matches!(record.field, CoffRelocationField::NoWrite) {
                continue;
            }
            if let CoffRelocationField::Encoded { bytes, .. } = record.field {
                widest = widest.max(u64::try_from(bytes.len()).unwrap_or(u64::MAX));
            }
            entries
                .entry(u64::from(record.field_offset().get()))
                .or_default()
                .push(record);
        }
        Self { entries, widest }
    }

    /// The indexed relocations whose field starts at `start`, in table order.
    #[must_use]
    pub fn at(&self, start: u64) -> &[CoffRelocationRecord<'data>] {
        match self.entries.get(&start) {
            Some(records) => records.as_slice(),
            None => &[],
        }
    }

    /// The encoded relocations whose field intersects the half-open range from `start` to `end`.
    ///
    /// Unsupported fields have no known width, so they never intersect a range.
    pub fn overlapping(
        &self,
        start: u64,
        end: u64,
    ) -> impl Iterator<Item = &CoffRelocationRecord<'data>> {
        let lowest = start.saturating_sub(self.widest.saturating_sub(1));
        let highest = end.max(lowest);
        self.entries
            .range(lowest..highest)
            .flat_map(move |(&field_start, records)| {
                records
                    .iter()
                    .filter(move |record| intersects(record, field_start, start))
            })
    }
}

/// Whether the encoded field at `field_start` extends past `start`.
fn intersects(record: &CoffRelocationRecord<'_>, field_start: u64, start: u64) -> bool {
    match record.field {
        CoffRelocationField::Encoded { bytes, .. } => {
            let width = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
            field_start
                .checked_add(width)
                .is_none_or(|field_end| field_end > start)
        }
        CoffRelocationField::NoWrite | CoffRelocationField::Unsupported { .. } => false,
    }
}
