use precision_binary_model::VirtualAddress;

use crate::query::interval_index::{Interval, IntervalIndex};

/// The decodes whose union is the code of one view.
///
/// Each block is decoded from its start to its end, so no decode hides an instruction of another.
/// A claimed range is a decode too wherever no block holds it, and from its start when that lies inside a block.
#[derive(Debug)]
pub(in crate::query::code) struct Streams<'a> {
    /// The blocks of the view.
    blocks: &'a IntervalIndex,
    /// The decodes claims add.
    claimed: IntervalIndex,
}

impl<'a> Streams<'a> {
    /// The decodes of `blocks` with those the claimed ranges `claims` add.
    pub(in crate::query::code) fn new(
        blocks: &'a IntervalIndex,
        claims: impl Iterator<Item = Interval>,
    ) -> Self {
        let mut added = Vec::new();
        for claim in claims {
            let Some(last) = claim.end_exclusive.get().checked_sub(1) else {
                continue;
            };
            // Inside a block, the claim reads its own way to the end of that block.
            if let Some(block_end) = blocks
                .holding(claim.start)
                .map(|block| block.end_exclusive)
                .max()
            {
                added.push(Interval {
                    end_exclusive: block_end.min(claim.end_exclusive),
                    ..claim
                });
            }
            let mut held: Vec<_> = blocks
                .intersecting(claim.start, VirtualAddress::new(last))
                .map(|block| (block.start, block.end_exclusive))
                .collect();
            held.sort_unstable();
            let mut from = claim.start;
            for (start, end) in held {
                if start > from {
                    added.push(Interval {
                        start: from,
                        end_exclusive: start,
                        entry: claim.entry,
                    });
                }
                from = from.max(end);
            }
            if from < claim.end_exclusive {
                added.push(Interval {
                    start: from,
                    ..claim
                });
            }
        }
        Self {
            blocks,
            claimed: IntervalIndex::new(added),
        }
    }

    /// Whether a block of the report or a decode of a claim starts at `address`.
    pub(in crate::query::code) fn starts_at(&self, address: VirtualAddress) -> bool {
        self.blocks.starts_at(address) || self.claimed.starts_at(address)
    }

    /// The lowest start above `address`.
    pub(super) fn next_start_after(&self, address: VirtualAddress) -> Option<VirtualAddress> {
        self.blocks
            .next_start_after(address)
            .into_iter()
            .chain(self.claimed.next_start_after(address))
            .min()
    }

    /// Whether a decode holds `address`.
    pub(super) fn holds(&self, address: VirtualAddress) -> bool {
        self.blocks.holding(address).next().is_some()
            || self.claimed.holding(address).next().is_some()
    }

    /// The decodes holding an address from `first` to `last`.
    pub(super) fn intersecting(
        &self,
        first: VirtualAddress,
        last: VirtualAddress,
    ) -> impl Iterator<Item = &Interval> {
        self.blocks
            .intersecting(first, last)
            .chain(self.claimed.intersecting(first, last))
    }
}
