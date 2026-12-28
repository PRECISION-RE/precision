use std::collections::{BTreeMap, BTreeSet};

use precision_binary_model::VirtualAddress;
use precision_pass_host::{PassBudget, PassStop};
use precision_static_analysis::{FunctionCandidate, TransferDestination};

use super::address_facts::AddressFacts;
use super::import_names::import_names;
use super::overlay::{ClaimOverlay, ClaimedCoverage};
use super::{FunctionRow, QueryView, RowSupport, TextFilter};

/// Which functions a search keeps.
#[derive(Debug, Clone, Default, bon::Builder)]
pub struct FunctionSearch<'a> {
    /// Lowest entry kept.
    pub first: Option<VirtualAddress>,
    /// Highest entry kept.
    pub last: Option<VirtualAddress>,
    /// What one of the function's names, or its import, satisfies.
    pub name: Option<TextFilter<'a>>,
}

impl QueryView {
    /// At most `limit` kept functions whose entry is above `after`, in entry order.
    ///
    /// The functions are the report's candidates and the entries claims give coverage to, contested or not.
    ///
    /// # Errors
    ///
    /// The stop of the query's budget.
    pub fn functions(
        &self,
        search: &FunctionSearch<'_>,
        after: Option<VirtualAddress>,
        limit: usize,
        budget: &PassBudget<'_>,
    ) -> Result<Vec<FunctionRow>, PassStop> {
        let overlay = self.overlay(budget)?;
        let facts = self.address_facts(budget)?;
        let imports = import_names(self.image());
        let candidates: BTreeMap<_, _> = self
            .report()
            .stored()
            .report
            .functions
            .iter()
            .map(|function| (function.entry, function))
            .collect();
        let entries: BTreeSet<_> = candidates
            .keys()
            .copied()
            .chain(overlay.coverage.keys().copied())
            .collect();
        let mut kept = Vec::new();
        for entry in entries
            .into_iter()
            .filter(|entry| after.is_none_or(|last| *entry > last))
            .filter(|entry| search.first.is_none_or(|first| *entry >= first))
            .filter(|entry| search.last.is_none_or(|last| *entry <= last))
        {
            if kept.len() == limit {
                break;
            }
            budget.checkpoint()?;
            let row = row(
                entry,
                candidates.get(&entry).copied(),
                &overlay,
                &facts,
                &imports,
            );
            let Some(filter) = &search.name else {
                kept.push(row);
                continue;
            };
            let names = row
                .names
                .iter()
                .map(|name| name.text.as_str())
                .chain(row.import.as_deref());
            for name in names {
                if filter.keeps(name, budget)? {
                    kept.push(row);
                    break;
                }
            }
        }
        Ok(kept)
    }
}

/// The listing row of the function at `entry`, a report candidate or an entry only claims give.
pub(super) fn row(
    entry: VirtualAddress,
    candidate: Option<&FunctionCandidate>,
    overlay: &ClaimOverlay,
    facts: &AddressFacts,
    imports: &BTreeMap<VirtualAddress, String>,
) -> FunctionRow {
    let thunk = candidate.and_then(|function| function.thunk.clone());
    let import = thunk.as_ref().and_then(|thunk| match thunk.destination {
        TransferDestination::ImportSlot(slot) => imports.get(&slot).cloned(),
        _ => None,
    });
    let mut seed_origins: Vec<_> = candidate
        .into_iter()
        .flat_map(|function| function.evidence.iter().map(|evidence| evidence.origin))
        .collect();
    seed_origins.sort_unstable();
    seed_origins.dedup();
    let coverage = overlay.coverage.get(&entry);
    FunctionRow {
        entry,
        names: facts.names.get(&entry).cloned().unwrap_or_default(),
        thunk,
        import,
        seed_origins,
        block_count: candidate.map(|function| function.blocks.len() as u64),
        returns: facts.returns.get(&entry).cloned().unwrap_or_default(),
        coverage: coverage.map_or(RowSupport::ReportCandidate, ClaimedCoverage::support),
        coverage_claims: coverage.map_or_default(|found| found.claims.iter().copied().collect()),
    }
}
