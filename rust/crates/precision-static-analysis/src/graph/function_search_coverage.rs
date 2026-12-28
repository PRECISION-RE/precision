//! Evidence for a stopped search, measured from the returned report so cache hits agree.

use precision_binary_model::VirtualAddress;
use precision_loader::LoadedImage;
use precision_pass_host::{PassBudget, PassStop};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ScopedMemory};

use super::{AnalysisDiagnosticKind, StaticAnalysis};

/// Search may stop anywhere. Uncovered executable bytes can also be padding or data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FunctionSearchCoverage {
    /// Address reported by the search, independent of the order of the executable ranges.
    pub stopped_at: VirtualAddress,
    /// File-backed executable address space, excluding virtual zero fill.
    pub executable_bytes: u64,
    /// Bytes in that space outside every returned basic block.
    pub outside_blocks: u64,
}

type Span = (u64, u64);

impl StaticAnalysis {
    /// Measures the gaps in the recovered blocks only if function discovery stopped early.
    ///
    /// Use the image from the same analysis. Shared blocks and overlapping ranges count once.
    ///
    /// # Errors
    /// The caller stopped or the bounded interval workspace could not be admitted.
    pub fn incomplete_search(
        &self,
        image: &LoadedImage,
        budget: &PassBudget<'_>,
    ) -> Result<Option<FunctionSearchCoverage>, PassStop> {
        budget.checkpoint()?;
        let Some(stop) = self
            .diagnostics
            .iter()
            .find(|entry| matches!(entry.kind, AnalysisDiagnosticKind::RoutineSearchStopped))
        else {
            return Ok(None);
        };
        let memory = ScopedMemory::new(budget.context());
        let mut count = image.sections().len() as u64;
        for function in &self.functions {
            budget.checkpoint()?;
            count = memory.checked_bytes(count, function.blocks.len() as u64)?;
        }
        let bytes = memory.checked_product(count, size_of::<Span>() as u64)?;
        let _grant = memory.reserve(bytes)?;
        let capacity =
            usize::try_from(count).map_err(|_| ResourceBoundError::RepresentationOverflow {
                bound: ResourceBound::PassMemory,
                value: count,
                maximum: usize::MAX as u64,
            })?;
        let mut ranges = Vec::new();
        ranges
            .try_reserve_exact(capacity)
            .map_err(PassStop::failed)?;
        for section in image.sections() {
            budget.checkpoint()?;
            if section.permissions().executable()
                && let Some(file) = section.file_range()
            {
                let start = section.runtime_range().start().get();
                // The loader proves file length fits the runtime range.
                ranges.push((start, start + file.length()));
            }
        }
        let split = ranges.len();
        for function in &self.functions {
            for block in &function.blocks {
                budget.checkpoint()?;
                ranges.push((block.start.get(), block.end_exclusive.get()));
            }
        }
        let (sections, blocks) = ranges.split_at_mut(split);
        let (executable_bytes, outside_blocks) =
            gaps(sections, blocks, &mut || budget.checkpoint())?;
        Ok(Some(FunctionSearchCoverage {
            stopped_at: stop.address,
            executable_bytes,
            outside_blocks,
        }))
    }
}

/// Yields the previously unseen part of each interval in ascending address order.
fn disjoint(spans: &mut [Span]) -> impl Iterator<Item = Span> {
    spans.sort_unstable();
    let mut end = 0;
    spans.iter().copied().filter_map(move |(start, stop)| {
        let start = start.max(end);
        if start >= stop {
            return None;
        }
        end = stop;
        Some((start, stop))
    })
}

/// Walk the two unions once. A block crossing a section boundary stays for the next section.
fn gaps<E>(
    executable: &mut [Span],
    blocks: &mut [Span],
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<(u64, u64), E> {
    let sections = disjoint(executable);
    checkpoint()?;
    let mut code = disjoint(blocks).peekable();
    checkpoint()?;
    let mut total = 0;
    let mut covered = 0;
    for (start, end) in sections {
        checkpoint()?;
        total += end - start;
        while let Some(&(lo, hi)) = code.peek() {
            checkpoint()?;
            if lo >= end {
                break;
            }
            covered += hi.min(end).saturating_sub(lo.max(start));
            if hi > end {
                break;
            }
            code.next();
        }
    }
    checkpoint()?;
    Ok((total, total - covered))
}

#[cfg(test)]
mod tests {
    use super::gaps;

    #[test]
    fn shared_blocks_do_not_hide_gaps_and_code_outside_the_image_does_not_count() {
        let mut files = [(40, 50), (10, 20), (12, 24), (60, 60)];
        let mut blocks = [(18, 44), (4, 12), (18, 44), (9, 11), (46, 48), (52, 70)];
        // [10, 12), [18, 24), [40, 44) and [46, 48) are covered.
        assert_eq!(
            gaps(&mut files, &mut blocks, &mut || Ok::<_, ()>(())),
            Ok((24, 10))
        );
    }

    #[test]
    fn a_stop_during_the_intersection_never_publishes_partial_totals() {
        let mut calls = 0;
        let result = gaps(&mut [(0, 100)], &mut [(0, 5), (10, 30)], &mut || {
            calls += 1;
            if calls == 5 { Err("stopped") } else { Ok(()) }
        });
        assert_eq!(result, Err("stopped"));
    }
}
