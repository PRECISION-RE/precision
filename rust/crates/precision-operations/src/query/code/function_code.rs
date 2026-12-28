use precision_binary_model::{StageAddress, VirtualAddress};
use precision_pass_host::PassBudget;
use precision_static_analysis::FunctionCandidate;

use super::code_describer::{CodeDescriber, CodePage};
use super::code_walk::CodeWalk;
use super::union_walk::Streams;
use super::{CodeFunction, CodeListing};
use crate::query::function_search::row;
use crate::query::interval_index::{Interval, IntervalIndex};
use crate::query::overlay::ClaimedCoverage;
use crate::query::{AddressPlacement, CodeError, QueryError, QueryView, RowSupport};

impl QueryView {
    /// One page of the code of the function holding `address`, of at most `limit` instructions above `after`.
    ///
    /// An entry selects its function; another address selects the highest entry not above it that holds it, and
    /// the lowest holder when every one is above it.
    /// The code is the blocks of the report candidate, a claimed coverage replaces them and a contested one adds
    /// every body to them.
    /// Each block of the report that holds a claimed byte is decoded from its own start.
    ///
    /// # Errors
    ///
    /// [`CodeError::Refused`] for an address no function answers and for a function without a byte in the file,
    /// and [`CodeError::Stopped`] for the stop of the query's budget.
    pub fn function_code(
        &self,
        address: StageAddress,
        after: Option<VirtualAddress>,
        limit: usize,
        budget: &mut PassBudget<'_>,
    ) -> Result<CodeListing, CodeError> {
        let runtime = match address {
            StageAddress::RuntimeImage(runtime) => runtime,
            StageAddress::FileImage(offset) => self
                .image()
                .mapping()
                .file_offset_to_runtime_address(offset)
                .map_err(|_| QueryError::OffsetUnmapped { offset })?,
        };
        let (_, placement) =
            AddressPlacement::locate(self.image(), StageAddress::RuntimeImage(runtime));
        let overlay = self.overlay(budget)?;
        let index = self.report().index();
        let holding: Vec<_> = overlay
            .holding(&index.holding(runtime), runtime)
            .into_iter()
            .map(|(entry, _, _)| entry)
            .collect();
        let entry = if index.candidate(runtime).is_some() || overlay.coverage.contains_key(&runtime)
        {
            runtime
        } else {
            holding
                .iter()
                .rev()
                .find(|&&entry| entry <= runtime)
                .or_else(|| holding.first())
                .copied()
                .ok_or(match placement {
                    AddressPlacement::OutsideImage => {
                        QueryError::AddressOutsideImage { address: runtime }
                    }
                    AddressPlacement::WithoutFileBytes => {
                        QueryError::AddressWithoutFileBytes { address: runtime }
                    }
                    AddressPlacement::FileBacked => QueryError::NoFunction { address: runtime },
                })?
        };
        let candidate = index
            .candidate(entry)
            .and_then(|position| self.report().stored().report.functions.get(position));
        let coverage = overlay.coverage.get(&entry);
        let ranges = code_ranges(candidate, coverage);
        let blocks = self.function_blocks(candidate, coverage);
        let claimed = overlay
            .claimed()
            .intersecting(VirtualAddress::new(0), VirtualAddress::new(u64::MAX))
            .filter(|interval| interval.entry == entry)
            .copied();
        let streams = Streams::new(&blocks, claimed);
        let walk = CodeWalk::new(self, ranges, streams);
        if walk.is_empty() {
            return Err(QueryError::FunctionWithoutFileBytes { entry }.into());
        }
        let describer = CodeDescriber::new(self, &overlay, budget)?;
        let page = CodePage { after, limit };
        let lines = describer.lines(&walk, page, budget)?;
        let function = CodeFunction {
            address: runtime,
            placement,
            function: row(
                entry,
                candidate,
                &overlay,
                describer.facts(),
                describer.imports(),
            ),
            holding,
        };
        Ok(CodeListing {
            function: Some(function),
            lines,
        })
    }
}

impl QueryView {
    /// The blocks whose decodes make the code of a function.
    ///
    /// Those of the report candidate, unless a claim replaces them, and every block of the report that holds a
    /// byte a claim gives the function.
    fn function_blocks(
        &self,
        candidate: Option<&FunctionCandidate>,
        coverage: Option<&ClaimedCoverage>,
    ) -> IntervalIndex {
        let mut blocks: Vec<_> = reported(candidate, coverage)
            .map(|(start, end_exclusive, entry)| Interval {
                start,
                end_exclusive,
                entry,
            })
            .collect();
        let report = self.report().index().blocks();
        for (first, last) in claimed_ranges(coverage) {
            blocks.extend(report.intersecting(first, last).copied());
        }
        IntervalIndex::new(blocks)
    }
}

/// The blocks of the report candidate that are the function's own, as start, end and entry.
///
/// A claimed coverage that no claim contests replaces them.
fn reported<'a>(
    candidate: Option<&'a FunctionCandidate>,
    coverage: Option<&ClaimedCoverage>,
) -> impl Iterator<Item = (VirtualAddress, VirtualAddress, VirtualAddress)> + 'a {
    let support = coverage.map(ClaimedCoverage::support);
    candidate
        .filter(|_| support.is_none_or(|support| support == RowSupport::Contested))
        .into_iter()
        .flat_map(|function| {
            function
                .blocks
                .iter()
                .map(move |block| (block.start, block.end_exclusive, function.entry))
        })
}

/// The stretches claims give a function, as first and last address.
fn claimed_ranges(
    coverage: Option<&ClaimedCoverage>,
) -> impl Iterator<Item = (VirtualAddress, VirtualAddress)> + '_ {
    coverage
        .into_iter()
        .flat_map(|coverage| coverage.bodies.iter().flatten())
        .filter_map(|&(start, length)| stretch(start, length))
}

/// The first and last address of `length` bytes from `start`.
fn stretch(start: VirtualAddress, length: u64) -> Option<(VirtualAddress, VirtualAddress)> {
    let end = start.get().saturating_add(length.checked_sub(1)?);
    Some((start, VirtualAddress::new(end)))
}

/// The stretches of code of a function, as first and last address.
fn code_ranges(
    candidate: Option<&FunctionCandidate>,
    coverage: Option<&ClaimedCoverage>,
) -> Vec<(VirtualAddress, VirtualAddress)> {
    reported(candidate, coverage)
        .filter_map(|(start, end_exclusive, _)| {
            stretch(start, end_exclusive.get().saturating_sub(start.get()))
        })
        .chain(claimed_ranges(coverage))
        .collect()
}
