//! The walk against the plain definition of the union, on random blocks, claims and spans.

use std::collections::BTreeSet;
use std::ops::Range;

use precision_binary_model::VirtualAddress;
use proptest::prelude::*;

use super::{Instructions, Steps, Streams};
use crate::query::interval_index::{Interval, IntervalIndex};

/// Addresses the walked memory holds, from zero.
const MEMORY: u64 = 96;

/// The longest instruction of the random memory.
const LONGEST: u8 = 6;

/// A memory whose instruction at each address has a length of its own.
struct Lengths(Vec<u8>);

impl Instructions for Lengths {
    type Instruction = ();

    fn instruction(&self, address: VirtualAddress) -> Option<(u64, ())> {
        let at = usize::try_from(address.get()).ok()?;
        self.0.get(at).map(|&length| (u64::from(length), ()))
    }
}

impl Lengths {
    fn length(&self, address: u64) -> u64 {
        u64::from(self.0[usize::try_from(address).unwrap()])
    }

    /// Where the decode of `count` instructions from `start` ends.
    fn end_after(&self, start: u64, count: u8) -> u64 {
        let mut at = start;
        for _ in 0..count {
            if at >= MEMORY {
                break;
            }
            at += self.length(at);
        }
        at
    }
}

/// The stretches of `within` whose addresses `held` rejects.
fn unheld(within: Range<u64>, held: impl Fn(u64) -> bool) -> Vec<Range<u64>> {
    let mut found: Vec<Range<u64>> = Vec::new();
    for address in within.filter(|&address| !held(address)) {
        match found.last_mut() {
            Some(last) if last.end == address => last.end += 1,
            _ => found.push(address..address + 1),
        }
    }
    found
}

/// The instructions of the view as the contract defines them.
fn defined(
    memory: &Lengths,
    blocks: &[Range<u64>],
    claims: &[Range<u64>],
    spans: &[(u64, u64)],
) -> Vec<u64> {
    let by_blocks = |address: u64| blocks.iter().any(|block| block.contains(&address));
    let mut decodes = blocks.to_vec();
    for claim in claims {
        let holding = blocks.iter().filter(|block| block.contains(&claim.start));
        if let Some(end) = holding.map(|block| block.end).max() {
            decodes.push(claim.start..end.min(claim.end));
        }
        decodes.extend(unheld(claim.clone(), by_blocks));
    }
    let between: Vec<_> = spans
        .iter()
        .flat_map(|&(first, last)| {
            unheld(first..last + 1, |address| {
                decodes.iter().any(|decode| decode.contains(&address))
            })
        })
        .collect();
    let mut found = BTreeSet::new();
    for decode in decodes.iter().chain(&between) {
        let mut at = decode.start;
        while at < decode.end && at < MEMORY {
            let end = at + memory.length(at);
            if spans.iter().any(|&(first, last)| at <= last && end > first) {
                found.insert(at);
            }
            at = end;
        }
    }
    found.into_iter().collect()
}

fn walked(
    memory: &Lengths,
    spans: &[(VirtualAddress, VirtualAddress)],
    streams: &Streams<'_>,
    after: Option<u64>,
) -> Vec<u64> {
    let checkpoint = || Ok(());
    let after = after.map(VirtualAddress::new);
    let mut steps = Steps::new(memory, spans, streams, after, &checkpoint).unwrap();
    let mut found = Vec::new();
    while let Some((address, ())) = steps.advance().unwrap() {
        found.push(address.get());
        assert!(found.len() <= memory.0.len(), "the walk does not end");
    }
    found
}

fn interval(range: &Range<u64>, entry: u64) -> Interval {
    Interval {
        start: VirtualAddress::new(range.start),
        end_exclusive: VirtualAddress::new(range.end),
        entry: VirtualAddress::new(entry),
    }
}

/// Ascending stretches that do not touch, from the addresses a mask keeps.
fn stretches(kept: &[bool]) -> Vec<(u64, u64)> {
    let mut found: Vec<(u64, u64)> = Vec::new();
    for (address, _) in (0..).zip(kept).filter(|&(_, &kept)| kept) {
        match found.last_mut() {
            Some(last) if last.1 + 1 == address => last.1 = address,
            _ => found.push((address, address)),
        }
    }
    found
}

/// Whole stretches of addresses kept or left out together.
fn masks() -> impl Strategy<Value = Vec<bool>> {
    prop::collection::vec((any::<bool>(), 1..24_usize), 1..12).prop_map(|runs| {
        let mut kept = Vec::new();
        for (keep, length) in runs {
            kept.extend(std::iter::repeat_n(keep, length));
        }
        kept.resize(usize::try_from(MEMORY).unwrap(), false);
        kept
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    #[test]
    fn the_walk_is_the_union_of_the_decodes_and_resumes_after_any_line(
        lengths in prop::collection::vec(1..=LONGEST, usize::try_from(MEMORY).unwrap()),
        blocks in prop::collection::vec((0..MEMORY, 1..6_u8), 0..5),
        claims in prop::collection::vec((0..MEMORY, 1..30_u64), 0..4),
        kept in masks(),
    ) {
        let memory = Lengths(lengths);
        let blocks: Vec<_> = blocks
            .into_iter()
            .map(|(start, count)| start..memory.end_after(start, count))
            .collect();
        let claims: Vec<_> = claims
            .into_iter()
            .map(|(start, length)| start..(start + length).min(MEMORY))
            .collect();
        let spans = stretches(&kept);
        let wanted = defined(&memory, &blocks, &claims, &spans);

        let index = IntervalIndex::new(
            blocks.iter().map(|block| interval(block, block.start)).collect(),
        );
        let streams = Streams::new(&index, claims.iter().map(|claim| interval(claim, claim.start)));
        let spans: Vec<_> = spans
            .iter()
            .map(|&(first, last)| (VirtualAddress::new(first), VirtualAddress::new(last)))
            .collect();
        let whole = walked(&memory, &spans, &streams, None);

        prop_assert_eq!(&whole, &wanted);
        for (position, &after) in whole.iter().enumerate() {
            prop_assert_eq!(
                walked(&memory, &spans, &streams, Some(after)),
                &whole[position + 1..],
                "after {}",
                after
            );
        }
    }
}
