use crate::{Claim, ClaimId, ClaimStatus, FactKey};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Reverse read dependencies of active reproducible analysis assertions.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct DependencyIndex {
    readers: BTreeMap<FactKey, BTreeMap<ClaimId, FactKey>>,
}

impl DependencyIndex {
    /// Indexes complete read slots; any retracted duplicate excludes its assertion.
    #[must_use]
    pub fn new<'a>(claims: impl IntoIterator<Item = &'a Claim>) -> Self {
        let mut unique = BTreeMap::new();
        for claim in claims {
            let entry = unique.entry(claim.id()).or_insert((claim, claim.status()));
            entry.1 = entry.1.max(claim.status());
        }
        let mut readers: BTreeMap<_, BTreeMap<_, _>> = BTreeMap::new();
        for (claim, status) in unique.into_values() {
            if status != ClaimStatus::Active || !claim.content().source().is_reproducible_analysis()
            {
                continue;
            }
            for &dependency in claim.content().dependencies() {
                readers
                    .entry(dependency)
                    .or_default()
                    .insert(claim.id(), claim.content().fact());
            }
        }
        Self { readers }
    }

    /// Sorted unique assertions requiring recomputation after changed effective read slots.
    ///
    /// Transitive output slots are conservative scheduling dependencies, including cycles.
    /// Source activation and current ranking do not hide stale retained analysis evidence.
    #[must_use]
    pub fn invalidated(&self, changed: &[FactKey]) -> Vec<ClaimId> {
        let mut visited: BTreeSet<_> = changed.iter().copied().collect();
        let mut pending: VecDeque<_> = visited.iter().copied().collect();
        let mut invalidated = BTreeSet::new();
        while let Some(fact) = pending.pop_front() {
            if let Some(readers) = self.readers.get(&fact) {
                for (&claim, &output) in readers {
                    invalidated.insert(claim);
                    if visited.insert(output) {
                        pending.push_back(output);
                    }
                }
            }
        }
        invalidated.into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_index_has_no_dependants() {
        let index = DependencyIndex::new(std::iter::empty());
        assert_eq!(index, DependencyIndex::default());
        assert_eq!(index.invalidated(&[]), []);
    }
}
