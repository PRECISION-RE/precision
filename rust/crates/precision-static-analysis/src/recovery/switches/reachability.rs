use std::collections::{BTreeMap, BTreeSet};

use precision_binary_model::VirtualAddress;
use precision_decoder::{ControlFlow, DecodedInstruction};
use precision_pass_host::{PassBudget, PassStop};

use super::super::{flow_facts::FlowFacts, graph::instruction_graph::end, seeds::Seeds};
use crate::JumpTable;

/// Drops what only code outside every remaining path supports, such as the cases of a table refused later.
///
/// An entry that instructions alone state is reached from them, never by itself.
pub(in crate::recovery) fn retain_reachable(
    declared_entries: &BTreeSet<VirtualAddress>,
    instructions: &mut BTreeMap<VirtualAddress, DecodedInstruction>,
    seeds: &mut Seeds,
    tables: &BTreeMap<VirtualAddress, JumpTable>,
    flow_facts: FlowFacts<'_>,
    budget: &mut PassBudget<'_>,
) -> Result<BTreeSet<VirtualAddress>, PassStop> {
    let mut queue = BTreeSet::new();
    for entry in declared_entries {
        let stands_alone = seeds.get(entry).is_none_or(|evidence| {
            evidence
                .iter()
                .any(|evidence| !evidence.origin.is_instruction())
        });
        if stands_alone {
            budget.charge::<VirtualAddress>(0)?;
            queue.insert(*entry);
        }
    }
    let mut stated = BTreeMap::<VirtualAddress, Vec<VirtualAddress>>::new();
    for (entry, evidence) in &*seeds {
        for source in evidence
            .iter()
            .filter(|evidence| evidence.origin == crate::SeedOrigin::OperandAddress)
            .filter_map(|evidence| evidence.source)
        {
            budget.charge_storage::<(VirtualAddress, VirtualAddress)>(0)?;
            stated.entry(source).or_default().push(*entry);
        }
    }
    let mut reached = BTreeSet::new();
    while let Some(address) = queue.pop_first() {
        if reached.contains(&address) {
            continue;
        }
        budget.charge::<VirtualAddress>(0)?;
        reached.insert(address);
        let Some(instruction) = instructions.get(&address) else {
            continue;
        };
        let flow = instruction.control_flow();
        let direct = flow.and_then(ControlFlow::direct_target);
        let continuation = flow
            .filter(|flow| flow_facts.has_fallthrough(*flow))
            .map(|_| end(address, instruction));
        let cases = tables
            .get(&address)
            .into_iter()
            .flat_map(|table| &table.entries)
            .map(|entry| entry.target);
        let entries = stated.get(&address).into_iter().flatten().copied();
        for target in direct
            .into_iter()
            .chain(continuation)
            .chain(cases)
            .chain(entries)
        {
            if !reached.contains(&target) && !queue.contains(&target) {
                budget.charge::<VirtualAddress>(0)?;
                budget.queue(queue.len().saturating_add(1))?;
                queue.insert(target);
            }
        }
    }
    instructions.retain(|address, _| reached.contains(address));
    seeds.retain(|address, evidence| {
        evidence.retain(|evidence| {
            !evidence.origin.is_instruction()
                || evidence
                    .source
                    .is_some_and(|source| reached.contains(&source))
        });
        reached.contains(address) && !evidence.is_empty()
    });
    Ok(reached)
}
