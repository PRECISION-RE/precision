use std::collections::BTreeSet;

use precision_binary_model::VirtualAddress;
use precision_pass_host::{PassBudget, PassStop};

use super::constants::MAX_PATH_INSTRUCTIONS;

/// Work and way of one search that goes back from an indexed jump.
#[derive(Debug, Default)]
pub(super) struct SearchTrace {
    /// Instructions between a bound and the jump, on every path.
    pub(super) path: BTreeSet<VirtualAddress>,
    steps: usize,
}

impl SearchTrace {
    /// Counts one instruction the search reads; the answer is whether it may read on.
    ///
    /// The count covers every path and every question the search asks on its way.
    /// A crafted image can lead thousands of branches to one jump, so the work of all of them has one limit.
    pub(super) fn step(&mut self, budget: &PassBudget<'_>) -> Result<bool, PassStop> {
        budget.checkpoint()?;
        self.steps = self.steps.saturating_add(1);
        Ok(self.steps <= MAX_PATH_INSTRUCTIONS)
    }

    /// Runs a search on the side: its work counts here, its way does not.
    pub(super) fn aside<T>(&mut self, search: impl FnOnce(&mut Self) -> T) -> T {
        let path = std::mem::take(&mut self.path);
        let found = search(self);
        self.path = path;
        found
    }
}
