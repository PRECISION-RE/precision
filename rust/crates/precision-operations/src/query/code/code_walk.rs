use precision_binary_model::VirtualAddress;
use precision_disassembly::{LinearSweep, SweepEntry};
use precision_pass_host::PassStop;

use super::union_walk::{Instructions, Steps, Streams};
use crate::query::QueryView;

/// One instruction of a view.
pub(super) struct Step<'a> {
    pub(super) address: VirtualAddress,
    pub(super) entry: SweepEntry,
    /// The bytes of the section from the address.
    pub(super) bytes: &'a [u8],
}

/// The stretches one view shows and the decodes that fill them.
pub(super) struct CodeWalk<'a> {
    view: &'a QueryView,
    /// File-backed stretches the view shows, as first and last address, ascending and disjoint.
    spans: Vec<(VirtualAddress, VirtualAddress)>,
    streams: Streams<'a>,
}

impl<'a> CodeWalk<'a> {
    /// The walk over the bytes the file holds of `wanted`, stretches given as first and last address.
    pub(super) fn new(
        view: &'a QueryView,
        wanted: impl IntoIterator<Item = (VirtualAddress, VirtualAddress)>,
        streams: Streams<'a>,
    ) -> Self {
        let image = view.image();
        let extents: Vec<_> = image
            .sections()
            .iter()
            .filter_map(|section| {
                let start = section.runtime_range().start();
                let length = image.section_bytes(view.bytes(), section).len() as u64;
                let last = start.get().saturating_add(length.checked_sub(1)?);
                Some((start, VirtualAddress::new(last)))
            })
            .collect();
        let mut spans: Vec<_> = wanted
            .into_iter()
            .flat_map(|(first, last)| {
                extents.iter().filter_map(move |&(start, end)| {
                    let (from, to) = (first.max(start), last.min(end));
                    (from <= to).then_some((from, to))
                })
            })
            .collect();
        spans.sort_unstable();
        spans.dedup_by(|next, kept| {
            let joins = next.0.get() <= kept.1.get().saturating_add(1);
            if joins {
                kept.1 = kept.1.max(next.1);
            }
            joins
        });
        Self {
            view,
            spans,
            streams,
        }
    }

    /// Whether the file holds no byte of what the view asked for.
    pub(super) fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }

    /// Whether the file holds a byte of what the view asked for at `address` or above.
    pub(super) fn reaches(&self, address: VirtualAddress) -> bool {
        self.spans.last().is_some_and(|&(_, last)| last >= address)
    }

    /// Whether a block starts at `address`.
    pub(super) fn starts_block(&self, address: VirtualAddress) -> bool {
        self.streams.starts_at(address)
    }

    /// The entry at `address` with the bytes of its section from there, `None` where the file holds no byte.
    pub(super) fn decode(&self, address: VirtualAddress) -> Option<Step<'a>> {
        let bytes = self
            .view
            .image()
            .mapped_bytes_at(self.view.bytes(), address)?;
        let entry = LinearSweep::builder()
            .decoder(self.view.decoder())
            .bytes(bytes)
            .start(address)
            .build()
            .ok()?
            .next()?;
        Some(Step {
            address,
            entry,
            bytes,
        })
    }

    /// The instructions of the view in address order, those above `after` when one is given.
    ///
    /// # Errors
    ///
    /// The stop `checkpoint` reports.
    pub(super) fn steps<'walk>(
        &'walk self,
        after: Option<VirtualAddress>,
        checkpoint: &'walk dyn Fn() -> Result<(), PassStop>,
    ) -> Result<Steps<'walk, Self>, PassStop> {
        Steps::new(self, &self.spans, &self.streams, after, checkpoint)
    }
}

impl<'a> Instructions for CodeWalk<'a> {
    type Instruction = Step<'a>;

    fn instruction(&self, address: VirtualAddress) -> Option<(u64, Step<'a>)> {
        let step = self.decode(address)?;
        Some((u64::from(step.entry.length()), step))
    }
}
