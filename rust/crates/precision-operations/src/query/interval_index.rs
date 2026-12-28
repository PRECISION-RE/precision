use precision_binary_model::VirtualAddress;

/// One half-open interval of the runtime image and the entry that owns it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Interval {
    pub(super) start: VirtualAddress,
    pub(super) end_exclusive: VirtualAddress,
    pub(super) entry: VirtualAddress,
}

/// Intervals that may overlap, ordered by start, answering which hold an address.
#[derive(Debug, Default)]
pub(super) struct IntervalIndex {
    intervals: Vec<Interval>,
    /// Length of the longest interval, which bounds how far before an address its holder can start.
    longest: u64,
}

impl IntervalIndex {
    pub(super) fn new(mut intervals: Vec<Interval>) -> Self {
        intervals.sort_unstable_by_key(|interval| (interval.start, interval.entry));
        let longest = intervals
            .iter()
            .map(|interval| {
                interval
                    .end_exclusive
                    .get()
                    .saturating_sub(interval.start.get())
            })
            .max()
            .unwrap_or_default();
        Self { intervals, longest }
    }

    /// Bytes the intervals keep in memory.
    pub(super) fn retained_bytes(&self) -> u64 {
        size_of_val(self.intervals.as_slice()) as u64
    }

    /// The intervals holding `address`, the nearest start first.
    pub(super) fn holding(&self, address: VirtualAddress) -> impl Iterator<Item = &Interval> {
        let after = self
            .intervals
            .partition_point(|interval| interval.start <= address);
        self.intervals
            .get(..after)
            .unwrap_or_default()
            .iter()
            .rev()
            .take_while(move |interval| {
                address.get().saturating_sub(interval.start.get()) < self.longest
            })
            .filter(move |interval| address < interval.end_exclusive)
    }

    /// The intervals holding an address from `first` to `last`, both included.
    pub(super) fn intersecting(
        &self,
        first: VirtualAddress,
        last: VirtualAddress,
    ) -> impl Iterator<Item = &Interval> {
        let above = self
            .intervals
            .partition_point(|interval| interval.start <= first);
        let inside = self
            .intervals
            .get(above..)
            .unwrap_or_default()
            .iter()
            .take_while(move |interval| interval.start <= last);
        self.holding(first).chain(inside)
    }

    /// Whether an interval starts at `address`.
    pub(super) fn starts_at(&self, address: VirtualAddress) -> bool {
        self.intervals
            .binary_search_by_key(&address, |interval| interval.start)
            .is_ok()
    }

    /// The lowest start above `address`.
    pub(super) fn next_start_after(&self, address: VirtualAddress) -> Option<VirtualAddress> {
        let after = self
            .intervals
            .partition_point(|interval| interval.start <= address);
        self.intervals.get(after).map(|interval| interval.start)
    }
}

#[cfg(test)]
mod tests {
    use precision_binary_model::VirtualAddress;

    use super::{Interval, IntervalIndex};

    fn interval(start: u64, end: u64, entry: u64) -> Interval {
        Interval {
            start: VirtualAddress::new(start),
            end_exclusive: VirtualAddress::new(end),
            entry: VirtualAddress::new(entry),
        }
    }

    #[test]
    fn an_address_is_held_by_every_interval_over_it_however_far_back_it_starts() {
        let index = IntervalIndex::new(vec![
            interval(0x20, 0x24, 2),
            interval(0x00, 0x80, 1),
            interval(0x30, 0x40, 3),
        ]);
        let holders = |address| {
            index
                .holding(VirtualAddress::new(address))
                .map(|found| found.entry.get())
                .collect::<Vec<_>>()
        };

        assert_eq!(holders(0x23), [2, 1]);
        assert_eq!(holders(0x24), [1]);
        assert_eq!(holders(0x3f), [3, 1]);
        assert_eq!(holders(0x80), [] as [u64; 0]);
    }

    #[test]
    fn the_intervals_of_a_stretch_are_those_holding_one_of_its_addresses() {
        let index = IntervalIndex::new(vec![
            interval(0x00, 0x20, 1),
            interval(0x10, 0x14, 2),
            interval(0x30, 0x40, 3),
            interval(0x40, 0x48, 4),
        ]);
        let found = |first, last| {
            let mut entries: Vec<_> = index
                .intersecting(VirtualAddress::new(first), VirtualAddress::new(last))
                .map(|found| found.entry.get())
                .collect();
            entries.sort_unstable();
            entries
        };

        assert_eq!(found(0x18, 0x30), [1, 3]);
        assert_eq!(found(0x10, 0x10), [1, 2]);
        assert_eq!(found(0x20, 0x2f), [] as [u64; 0]);
        assert_eq!(found(0x00, 0xff), [1, 2, 3, 4]);
    }

    #[test]
    fn the_next_start_is_above_the_address() {
        let index = IntervalIndex::new(vec![interval(0x10, 0x20, 1), interval(0x20, 0x30, 1)]);
        let next = |address| {
            index
                .next_start_after(VirtualAddress::new(address))
                .map(VirtualAddress::get)
        };

        assert_eq!(next(0), Some(0x10));
        assert_eq!(next(0x10), Some(0x20));
        assert_eq!(next(0x20), None);
        assert!(index.starts_at(VirtualAddress::new(0x20)));
        assert!(!index.starts_at(VirtualAddress::new(0x21)));
    }
}
