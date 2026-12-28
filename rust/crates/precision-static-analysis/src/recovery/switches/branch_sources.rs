use std::collections::BTreeMap;

use precision_binary_model::VirtualAddress;
use precision_decoder::{ControlFlow, DecodedInstruction, GuardEdge, InstructionLength};
use precision_pass_host::{PassBudget, PassStop};

use super::super::{flow_facts::FlowFacts, graph::instruction_graph::end};

/// Near jumps and conditional branches of the decoded instructions, by destination.
#[derive(Debug, Default)]
pub(in crate::recovery) struct BranchSources {
    by_target: BTreeMap<VirtualAddress, Vec<VirtualAddress>>,
}

impl BranchSources {
    /// Keeps the branch of one newly decoded instruction; calls and unresolved transfers have no entry.
    pub(in crate::recovery) fn record(
        &mut self,
        source: VirtualAddress,
        flow: ControlFlow,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), PassStop> {
        let (ControlFlow::DirectJump(target) | ControlFlow::ConditionalBranch(target)) = flow
        else {
            return Ok(());
        };
        budget.charge_storage::<(VirtualAddress, VirtualAddress)>(0)?;
        self.by_target.entry(target).or_default().push(source);
        Ok(())
    }

    /// Whether a conditional branch at a lower address leads to `target`.
    pub(in crate::recovery) fn has_condition_before(
        &self,
        instructions: &BTreeMap<VirtualAddress, DecodedInstruction>,
        target: VirtualAddress,
    ) -> bool {
        self.by_target
            .get(&target)
            .into_iter()
            .flatten()
            .filter(|source| **source < target)
            .any(|source| {
                matches!(
                    instructions
                        .get(source)
                        .and_then(DecodedInstruction::control_flow),
                    Some(ControlFlow::ConditionalBranch(_))
                )
            })
    }

    /// Instructions that lead to `target` without a call, each with the edge that does.
    pub(super) fn predecessors<'a>(
        &'a self,
        instructions: &'a BTreeMap<VirtualAddress, DecodedInstruction>,
        target: VirtualAddress,
        flow_facts: FlowFacts<'a>,
    ) -> impl Iterator<Item = (VirtualAddress, GuardEdge)> + 'a {
        let first = VirtualAddress::new(
            target
                .get()
                .saturating_sub(u64::from(InstructionLength::longest().get())),
        );
        let previous = instructions
            .range(first..target)
            .filter(move |&(address, instruction)| {
                end(*address, instruction) == target
                    && instruction
                        .control_flow()
                        .is_some_and(|flow| flow_facts.has_fallthrough(flow))
            })
            .map(|(address, _)| (*address, GuardEdge::Fallthrough));
        self.by_target
            .get(&target)
            .into_iter()
            .flatten()
            .map(|source| (*source, GuardEdge::Taken))
            .chain(previous)
    }
}
