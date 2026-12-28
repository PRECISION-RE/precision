use super::graph_inputs::GraphInputs;
use precision_binary_model::VirtualAddress;
use precision_decoder::{ControlFlow, DecodedInstruction};
use precision_pass_host::{PassBudget, PassStop};
use std::collections::BTreeSet;

pub(in crate::recovery) fn end(
    address: VirtualAddress,
    instruction: &DecodedInstruction,
) -> VirtualAddress {
    VirtualAddress::new(
        address
            .get()
            .saturating_add(u64::from(instruction.length().get())),
    )
}

pub(in crate::recovery) fn local_successors<'a>(
    address: VirtualAddress,
    instruction: &DecodedInstruction,
    inputs: &'a GraphInputs<'_>,
) -> impl Iterator<Item = VirtualAddress> + 'a {
    let flow = instruction.control_flow();
    let branch = match flow {
        Some(ControlFlow::DirectJump(target) | ControlFlow::ConditionalBranch(target)) => {
            Some(target)
        }
        _ => None,
    };
    let next = flow
        .filter(|flow| inputs.flow_facts.has_fallthrough(*flow))
        .map(|_| end(address, instruction));
    let cases = inputs
        .tables
        .get(&address)
        .into_iter()
        .flat_map(|table| &table.entries)
        .map(|entry| entry.target);
    [branch, next].into_iter().flatten().chain(cases)
}

pub(in crate::recovery) fn members(
    entry: VirtualAddress,
    inputs: &GraphInputs<'_>,
    budget: &mut PassBudget<'_>,
) -> Result<BTreeSet<VirtualAddress>, PassStop> {
    members_from(entry, entry, inputs, budget)
}

pub(in crate::recovery) fn members_from(
    entry: VirtualAddress,
    start: VirtualAddress,
    inputs: &GraphInputs<'_>,
    budget: &mut PassBudget<'_>,
) -> Result<BTreeSet<VirtualAddress>, PassStop> {
    let instructions = inputs.instructions;
    let seeds = inputs.seeds;
    let mut members = BTreeSet::new();
    let mut queue = BTreeSet::from([start]);
    while let Some(address) = queue.pop_first() {
        budget.charge::<VirtualAddress>(0)?;
        if (address != entry && seeds.contains_key(&address)) || members.contains(&address) {
            continue;
        }
        let Some(instruction) = instructions.get(&address) else {
            continue;
        };
        members.insert(address);
        for target in local_successors(address, instruction, inputs) {
            if !members.contains(&target) && !queue.contains(&target) {
                budget.queue(queue.len().saturating_add(1))?;
                queue.insert(target);
            }
        }
    }
    Ok(members)
}
