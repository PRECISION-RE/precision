use std::collections::{BTreeMap, BTreeSet};

use precision_binary_model::VirtualAddress;
use precision_decoder::{DecodedInstruction, GuardEdge, ValuePlace};
use precision_pass_host::{PassBudget, PassStop};

use super::super::{flow_facts::FlowFacts, seeds::Seeds};
use super::{BranchSources, earlier_place::earlier_place, search_trace::SearchTrace};

/// Dispatches by the address of each case they reach.
pub(super) type CaseSources = BTreeMap<VirtualAddress, BTreeSet<VirtualAddress>>;

/// Follows a value back over every path that leads to an instruction.
///
/// The value is followed through copies between registers and through loads from memory that nothing writes since.
/// Entering a function ends the search: its callers can pass any value.
#[derive(Debug, Clone, Copy, bon::Builder)]
pub(super) struct RegisterOrigins<'a> {
    pub(super) instructions: &'a BTreeMap<VirtualAddress, DecodedInstruction>,
    seeds: &'a Seeds,
    branch_sources: &'a BranchSources,
    case_sources: &'a CaseSources,
    flow_facts: FlowFacts<'a>,
}

impl RegisterOrigins<'_> {
    /// What settles the value `place` holds before `start`, one item for each settling instruction.
    ///
    /// `settle` reads one instruction, the edge that leaves it and the place that holds the value after it.
    /// Nothing is returned when a path reaches an instruction that changes the value and settles nothing.
    /// `trace` receives every address the search went through, and ends a search that reads too much.
    pub(super) fn before<T>(
        &self,
        start: VirtualAddress,
        place: ValuePlace,
        trace: &mut SearchTrace,
        budget: &PassBudget<'_>,
        mut settle: impl FnMut(
            VirtualAddress,
            GuardEdge,
            ValuePlace,
            &mut SearchTrace,
        ) -> Result<Option<T>, PassStop>,
    ) -> Result<Option<Vec<T>>, PassStop> {
        let mut pending = vec![(start, place)];
        let mut visited = BTreeSet::new();
        let mut settled = Vec::new();
        while let Some((address, place)) = pending.pop() {
            if !visited.insert((address, place)) {
                continue;
            }
            trace.path.insert(address);
            if self.seeds.contains_key(&address) {
                return Ok(None);
            }
            let mut reached = false;
            for (source, edge) in self.predecessors(address) {
                reached = true;
                if !trace.step(budget)? {
                    return Ok(None);
                }
                if let Some(origin) = settle(source, edge, place, trace)? {
                    settled.push(origin);
                    continue;
                }
                let Some(earlier) = self
                    .instructions
                    .get(&source)
                    .and_then(|instruction| earlier_place(instruction.typed(), place))
                else {
                    return Ok(None);
                };
                pending.push((source, earlier));
            }
            if !reached {
                return Ok(None);
            }
        }
        Ok(Some(settled))
    }

    /// The instruction before `address`, when it falls through and nothing else leads there.
    pub(super) fn only_predecessor(&self, address: VirtualAddress) -> Option<VirtualAddress> {
        if self.seeds.contains_key(&address) {
            return None;
        }
        let mut predecessors = self.predecessors(address);
        let (source, GuardEdge::Fallthrough) = predecessors.next()? else {
            return None;
        };
        predecessors.next().is_none().then_some(source)
    }

    fn predecessors(
        &self,
        address: VirtualAddress,
    ) -> impl Iterator<Item = (VirtualAddress, GuardEdge)> + '_ {
        let dispatches = self
            .case_sources
            .get(&address)
            .into_iter()
            .flatten()
            .map(|dispatch| (*dispatch, GuardEdge::Taken));
        self.branch_sources
            .predecessors(self.instructions, address, self.flow_facts)
            .chain(dispatches)
    }
}
