use std::collections::{BTreeMap, BTreeSet};

use precision_binary_model::VirtualAddress;

use super::super::switches::BranchSources;
use super::recovered_code::RecoveredCode;
use crate::{JumpTable, SeedOrigin};

/// Tells the blocks of a function from entries by what recovered code does to reach them.
#[derive(Debug)]
pub(in crate::recovery) struct InnerBlocks<'a> {
    code: RecoveredCode<'a>,
    branch_sources: &'a BranchSources,
    /// Cases that a switch before them leads to.
    cases: BTreeSet<VirtualAddress>,
}

impl<'a> InnerBlocks<'a> {
    pub(in crate::recovery) fn new(
        code: RecoveredCode<'a>,
        branch_sources: &'a BranchSources,
        tables: &BTreeMap<VirtualAddress, JumpTable>,
    ) -> Self {
        let cases = tables
            .values()
            .flat_map(|table| table.entries.iter().map(|entry| (table.dispatch, entry)))
            .filter(|(dispatch, entry)| *dispatch < entry.target)
            .map(|(_, entry)| entry.target)
            .collect();
        Self {
            code,
            branch_sources,
            cases,
        }
    }

    /// Whether recovered code shows that `address` starts a block of a function.
    ///
    /// The instruction before it runs on into it.
    /// Otherwise a conditional branch or a switch before it leads there, and no linker filler precedes it.
    /// With filler it can be a function, since a compiler also ends a function by a conditional jump to another one.
    /// A branch after it proves nothing: the loop of a function can return to its first instruction.
    pub(in crate::recovery) fn holds(&self, address: VirtualAddress) -> bool {
        let boundary = self.code.boundary();
        self.is_run_into(address)
            || (self.cases.contains(&address)
                || self.code.switch_data.can_lead_to(address)
                || self
                    .branch_sources
                    .has_condition_before(self.code.instructions, address))
                && !boundary.follows_linker_filler(address)
    }

    fn is_run_into(&self, address: VirtualAddress) -> bool {
        self.code.boundary().is_run_into(address)
    }

    /// Entries that the code decoded after them shows to be such blocks.
    ///
    /// An entry that a call or a declaration also supports is none.
    /// One that opens a frame is a block only when code runs on into it: functions share such routines by a branch.
    pub(in crate::recovery) fn entries(&self) -> BTreeSet<VirtualAddress> {
        self.code
            .seeds
            .iter()
            .filter(|(entry, evidence)| {
                let rests_on = |test: fn(SeedOrigin) -> bool| {
                    evidence.iter().all(|evidence| test(evidence.origin))
                };
                rests_on(SeedOrigin::rests_on_its_code) && self.holds(**entry)
                    || rests_on(|origin| origin == SeedOrigin::ProloguePattern)
                        && self.is_run_into(**entry)
            })
            .map(|(entry, _)| *entry)
            .collect()
    }
}
