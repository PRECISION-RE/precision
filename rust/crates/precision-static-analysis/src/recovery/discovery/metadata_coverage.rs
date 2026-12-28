use precision_binary_model::VirtualAddress;
use precision_loader::LoadedImage;
use precision_pass_host::{PassBudget, PassStop};
use std::num::NonZeroU8;
use std::ops::Range;

/// Parsed import data excluded from unsupported byte-pattern entry hypotheses.
#[derive(Debug)]
pub(in crate::recovery) struct MetadataCoverage {
    ranges: Vec<Range<u64>>,
}

#[cfg(test)]
mod tests;

impl MetadataCoverage {
    pub(in crate::recovery) fn collect(
        image: &LoadedImage,
        budget: &mut PassBudget<'_>,
    ) -> Result<Self, PassStop> {
        let mut ranges = Vec::new();
        for module in image.imports() {
            budget.checkpoint()?;
            if let Some(range) = module.descriptor_range() {
                budget.charge::<Range<u64>>(0)?;
                ranges.push(range.start().get()..range.end_exclusive());
            }
            for symbol in module.symbols() {
                budget.checkpoint()?;
                if let Some(end) = symbol.slot().get().checked_add(size_of::<u32>() as u64) {
                    budget.charge::<Range<u64>>(0)?;
                    ranges.push(symbol.slot().get()..end);
                }
            }
        }
        ranges.sort_unstable_by_key(|range| range.start);
        ranges.dedup_by(|later, previous| {
            if later.start <= previous.end {
                previous.end = previous.end.max(later.end);
                true
            } else {
                false
            }
        });
        budget.checkpoint()?;
        Ok(Self { ranges })
    }

    pub(in crate::recovery) fn contains(&self, address: VirtualAddress) -> bool {
        self.ranges
            .partition_point(|range| range.start <= address.get())
            .checked_sub(1)
            .and_then(|index| self.ranges.get(index))
            .is_some_and(|range| range.contains(&address.get()))
    }

    /// Any intersecting metadata byte; unrepresentable extents are excluded.
    pub(in crate::recovery) fn overlaps(&self, address: VirtualAddress, length: NonZeroU8) -> bool {
        let Some(end) = address.get().checked_add(u64::from(length.get())) else {
            return true;
        };
        let index = self
            .ranges
            .partition_point(|range| range.end <= address.get());
        self.ranges
            .get(index)
            .is_some_and(|range| range.start < end)
    }
}
