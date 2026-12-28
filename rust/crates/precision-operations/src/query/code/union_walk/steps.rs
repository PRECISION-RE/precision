use precision_binary_model::VirtualAddress;
use precision_pass_host::PassStop;

use super::instructions::{Instructions, LONGEST_INSTRUCTION_BYTES};
use super::streams::Streams;

/// One decode under way: the next position and the address it stops before.
#[derive(Debug, Clone, Copy)]
struct Cursor {
    at: VirtualAddress,
    end_exclusive: VirtualAddress,
}

/// The instructions of a view in address order, produced one at a time.
pub(in crate::query::code) struct Steps<'walk, I> {
    instructions: &'walk I,
    /// The stretches the view shows, as first and last address, ascending and disjoint.
    spans: &'walk [(VirtualAddress, VirtualAddress)],
    streams: &'walk Streams<'walk>,
    /// Observes the deadline of the query, once for each instruction read.
    checkpoint: &'walk dyn Fn() -> Result<(), PassStop>,
    /// Position of the span being walked.
    span: usize,
    cursors: Vec<Cursor>,
    /// Bytes below this address are held by an activated decode or by a decode between two of them.
    covered: VirtualAddress,
    /// Every decode starting at or below this address is activated.
    activated: VirtualAddress,
    /// The last instruction produced, above which every following one stands.
    produced: Option<VirtualAddress>,
}

impl<'walk, I: Instructions> Steps<'walk, I> {
    /// The instructions of the view, those above `after` when one is given.
    ///
    /// `after` is an instruction of this view: the walk resumes there without decoding what came before.
    ///
    /// # Errors
    ///
    /// The stop `checkpoint` reports.
    pub(in crate::query::code) fn new(
        instructions: &'walk I,
        spans: &'walk [(VirtualAddress, VirtualAddress)],
        streams: &'walk Streams<'walk>,
        after: Option<VirtualAddress>,
        checkpoint: &'walk dyn Fn() -> Result<(), PassStop>,
    ) -> Result<Self, PassStop> {
        let mut steps = Self {
            instructions,
            spans,
            streams,
            checkpoint,
            span: 0,
            cursors: Vec::new(),
            covered: VirtualAddress::new(0),
            activated: VirtualAddress::new(0),
            produced: after,
        };
        match after {
            None => steps.enter(0)?,
            Some(after) => steps.resume(after)?,
        }
        Ok(steps)
    }

    /// The next instruction with its address.
    ///
    /// # Errors
    ///
    /// The stop of the checkpoint.
    pub(in crate::query::code) fn advance(
        &mut self,
    ) -> Result<Option<(VirtualAddress, I::Instruction)>, PassStop> {
        loop {
            let Some(&(first, last)) = self.spans.get(self.span) else {
                return Ok(None);
            };
            (self.checkpoint)()?;
            self.activate(last);
            let Some(lowest) = self
                .cursors
                .iter()
                .map(|cursor| cursor.at)
                .min()
                .filter(|&lowest| lowest <= last)
            else {
                self.enter(self.span + 1)?;
                continue;
            };
            let read = self.instructions.instruction(lowest);
            let length = read.as_ref().map_or(1, |(length, _)| *length);
            let next = VirtualAddress::new(lowest.get().saturating_add(length.max(1)));
            // Every decode standing here read this instruction and goes on after it.
            self.cursors.retain_mut(|cursor| {
                if cursor.at == lowest {
                    cursor.at = next;
                }
                cursor.at < cursor.end_exclusive && cursor.at > lowest
            });
            if next <= first || self.produced.is_some_and(|produced| lowest <= produced) {
                continue;
            }
            if let Some((_, instruction)) = read {
                self.produced = Some(lowest);
                return Ok(Some((lowest, instruction)));
            }
        }
    }

    /// The position after the instruction at `address`, `None` past the address space.
    fn following(&self, address: VirtualAddress) -> Result<Option<VirtualAddress>, PassStop> {
        (self.checkpoint)()?;
        let length = self
            .instructions
            .instruction(address)
            .map_or(1, |(length, _)| length);
        Ok(address
            .get()
            .checked_add(length.max(1))
            .map(VirtualAddress::new))
    }

    /// Starts the decodes of the span at `position` from its first address.
    fn enter(&mut self, position: usize) -> Result<(), PassStop> {
        self.span = position;
        self.cursors.clear();
        let Some(&(first, _)) = self.spans.get(position) else {
            return Ok(());
        };
        self.covered = first;
        self.activated = first;
        self.join(first, |_, end| end > first)
    }

    /// Restores the decodes under way after the instruction at `after` was produced.
    fn resume(&mut self, after: VirtualAddress) -> Result<(), PassStop> {
        let spans = self.spans;
        let position = spans.partition_point(|&(_, last)| last < after);
        let Some(&(first, last)) = spans.get(position) else {
            self.span = spans.len();
            return Ok(());
        };
        if after < first {
            return self.enter(position);
        }
        self.span = position;
        self.covered = after;
        self.activated = after;
        let held = self.streams.holds(after);
        self.join(after, |start, _| start > after)?;
        if held {
            return Ok(());
        }
        // The instruction was read between two decodes: that one goes on to the next start.
        let Some(next) = self.following(after)? else {
            return Ok(());
        };
        let end = self.gap_end(after, last);
        if next < end {
            self.cursors.push(Cursor {
                at: next,
                end_exclusive: end,
            });
        }
        self.covered = self.covered.max(end);
        Ok(())
    }

    /// Activates the decodes that reach `address`, each advanced to its first instruction `kept` accepts.
    ///
    /// `kept` is given the start and the end of an instruction of the decode.
    /// A decode that ends before the address reaches it when its last instruction runs over its end.
    fn join(
        &mut self,
        address: VirtualAddress,
        kept: impl Fn(VirtualAddress, VirtualAddress) -> bool,
    ) -> Result<(), PassStop> {
        let lowest =
            VirtualAddress::new(address.get().saturating_sub(LONGEST_INSTRUCTION_BYTES - 1));
        let streams = self.streams;
        for interval in streams
            .intersecting(lowest, address)
            .filter(|interval| interval.start <= address)
        {
            if interval.end_exclusive > address {
                self.covered = self.covered.max(interval.end_exclusive);
            }
            let mut at = interval.start;
            while at < interval.end_exclusive {
                let Some(next) = self.following(at)? else {
                    break;
                };
                if kept(at, next) {
                    self.cursors.push(Cursor {
                        at,
                        end_exclusive: interval.end_exclusive,
                    });
                    break;
                }
                at = next;
            }
        }
        Ok(())
    }

    /// Where the decode between two decodes that stands at `from` stops.
    fn gap_end(&self, from: VirtualAddress, last: VirtualAddress) -> VirtualAddress {
        let limit = VirtualAddress::new(last.get().saturating_add(1));
        self.streams
            .next_start_after(from)
            .map_or(limit, |start| start.min(limit))
    }

    /// Activates every decode that starts at or below the lowest position, and the decode between two of them
    /// when no position is left.
    fn activate(&mut self, last: VirtualAddress) {
        loop {
            let lowest = self.cursors.iter().map(|cursor| cursor.at).min();
            let start = self.streams.next_start_after(self.activated);
            if lowest.is_none()
                && self.covered <= last
                && start.is_none_or(|start| self.covered < start)
            {
                let end = self.gap_end(self.covered, last);
                self.cursors.push(Cursor {
                    at: self.covered,
                    end_exclusive: end,
                });
                self.covered = end;
                continue;
            }
            let Some(start) =
                start.filter(|&start| start <= last && lowest.is_none_or(|lowest| start <= lowest))
            else {
                return;
            };
            self.activated = start;
            let streams = self.streams;
            for interval in streams
                .intersecting(start, start)
                .filter(|interval| interval.start == start)
            {
                self.covered = self.covered.max(interval.end_exclusive);
                self.cursors.push(Cursor {
                    at: start,
                    end_exclusive: interval.end_exclusive,
                });
            }
        }
    }
}
