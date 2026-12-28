use super::super::{recursive_analysis::diagnostic, transfer_resolver::TransferResolver};
use super::graph_inputs::GraphInputs;
use super::instruction_graph::{end, local_successors, members};
use crate::graph::{
    AnalysisDiagnostic, AnalysisDiagnosticKind, BasicBlock, ControlFlowEdge, EdgeKind,
    FunctionCandidate, StaticAnalysis,
};
use precision_binary_model::VirtualAddress;
use precision_decoder::{ControlFlow, DecodedInstruction};
use precision_loader::LoadedImage;
use precision_pass_host::PassBudget;
use precision_pass_host::PassStop;
use std::collections::BTreeSet;

/// Build body hypotheses after the complete set of call-derived entries is known.
pub(in crate::recovery) fn build(
    inputs: GraphInputs<'_>,
    image: &LoadedImage,
    mut diagnostics: Vec<AnalysisDiagnostic>,
    budget: &mut PassBudget<'_>,
) -> Result<StaticAnalysis, PassStop> {
    let instructions = inputs.instructions;
    let seeds = inputs.seeds;
    let resolver = TransferResolver::builder()
        .instructions(instructions)
        .image(image)
        .budget(budget)
        .build()?;
    let mut covered_until = 0;
    let mut references = Vec::new();
    let mut function_property_reads = BTreeSet::new();
    for (address, instruction) in instructions {
        if let Some(ControlFlow::DirectCall(target)) = instruction.control_flow()
            && !function_property_reads.contains(&target)
        {
            budget.charge::<VirtualAddress>(0)?;
            function_property_reads.insert(target);
        }
        if address.get() < covered_until {
            diagnostic(
                &mut diagnostics,
                *address,
                AnalysisDiagnosticKind::Overlap,
                budget,
            )?;
        }
        covered_until = covered_until.max(end(*address, instruction).get());
        if instruction.control_flow() != Some(ControlFlow::Next) {
            references.extend(edges(*address, instruction, &inputs, &resolver, budget)?);
        }
    }
    let mut functions = Vec::new();
    for (entry, evidence) in seeds {
        let members = members(*entry, &inputs, budget)?;
        let blocks = blocks(*entry, &members, &inputs, &resolver, budget)?;
        let thunk = if matches!(
            instructions
                .get(entry)
                .and_then(DecodedInstruction::control_flow),
            Some(ControlFlow::DirectJump(_) | ControlFlow::IndirectJump(_))
        ) {
            resolver.resolve(*entry, budget)?
        } else {
            None
        };
        budget.charge::<FunctionCandidate>(0)?;
        functions.push(
            FunctionCandidate::builder()
                .entry(*entry)
                .evidence(evidence.iter().copied().collect())
                .blocks(blocks)
                .maybe_thunk(thunk)
                .build(),
        );
    }
    diagnostics.sort_by_key(|item| item.address);
    let call_graph = super::call_graph::build(&functions, budget)?;
    Ok(StaticAnalysis::builder()
        .call_graph(call_graph)
        .function_property_reads(function_property_reads.into_iter().collect())
        .functions(functions)
        .references(references)
        .diagnostics(diagnostics)
        .build())
}

fn blocks(
    entry: VirtualAddress,
    members: &BTreeSet<VirtualAddress>,
    inputs: &GraphInputs<'_>,
    resolver: &TransferResolver<'_>,
    budget: &mut PassBudget<'_>,
) -> Result<Vec<BasicBlock>, PassStop> {
    let instructions = inputs.instructions;
    let seeds = inputs.seeds;
    let mut leaders = BTreeSet::from([entry]);
    for address in members {
        let Some(instruction) = instructions.get(address) else {
            continue;
        };
        if instruction.control_flow() != Some(ControlFlow::Next) {
            for target in local_successors(*address, instruction, inputs) {
                leaders.insert(target);
            }
        }
    }
    let mut remaining = members.clone();
    let mut blocks = Vec::new();
    while let Some(start) = remaining.pop_first() {
        let mut address = start;
        while let Some(instruction) = instructions.get(&address) {
            budget.charge::<VirtualAddress>(0)?;
            let next = end(address, instruction);
            if instruction.control_flow() == Some(ControlFlow::Next)
                && !leaders.contains(&next)
                && remaining.remove(&next)
            {
                address = next;
                continue;
            }
            let mut successors = edges(address, instruction, inputs, resolver, budget)?;
            for edge in &mut successors {
                if matches!(instruction.control_flow(), Some(ControlFlow::DirectJump(_)))
                    && edge
                        .target
                        .is_some_and(|target| target != entry && seeds.contains_key(&target))
                {
                    edge.kind = EdgeKind::TailCall;
                }
            }
            budget.charge::<BasicBlock>(0)?;
            blocks.push(
                BasicBlock::builder()
                    .start(start)
                    .end_exclusive(next)
                    .successors(successors)
                    .build(),
            );
            break;
        }
    }
    Ok(blocks)
}

fn edges(
    address: VirtualAddress,
    instruction: &DecodedInstruction,
    inputs: &GraphInputs<'_>,
    resolver: &TransferResolver<'_>,
    budget: &mut PassBudget<'_>,
) -> Result<Vec<ControlFlowEdge>, PassStop> {
    let resolution = resolver.resolve(address, budget)?;
    let flow = instruction.control_flow();
    let (kind, target, pointer_slot) = match flow {
        Some(ControlFlow::Next) => (EdgeKind::Fallthrough, Some(end(address, instruction)), None),
        Some(ControlFlow::DirectCall(target)) => (EdgeKind::Call, Some(target), None),
        Some(ControlFlow::DirectJump(target) | ControlFlow::ConditionalBranch(target)) => {
            (EdgeKind::Branch, Some(target), None)
        }
        Some(ControlFlow::IndirectCall(slot)) => (EdgeKind::IndirectCall, None, slot),
        Some(ControlFlow::IndirectJump(slot)) => (EdgeKind::IndirectJump, None, slot),
        Some(ControlFlow::Return) => (EdgeKind::Return, None, None),
        Some(ControlFlow::Interrupt) => (EdgeKind::Interrupt, None, None),
        Some(ControlFlow::Exception) => (EdgeKind::Exception, None, None),
        Some(ControlFlow::FarTransfer) => (EdgeKind::FarTransfer, None, None),
        None => (EdgeKind::Unknown, None, None),
    };
    budget.charge::<ControlFlowEdge>(0)?;
    let mut edges = vec![
        ControlFlowEdge::builder()
            .source(address)
            .maybe_target(target)
            .maybe_pointer_slot(pointer_slot)
            .kind(kind)
            .maybe_resolution(resolution)
            .build(),
    ];
    if kind != EdgeKind::Fallthrough
        && flow.is_some_and(|flow| inputs.flow_facts.has_fallthrough(flow))
    {
        budget.charge::<ControlFlowEdge>(0)?;
        edges.push(
            ControlFlowEdge::builder()
                .source(address)
                .target(end(address, instruction))
                .kind(EdgeKind::Fallthrough)
                .build(),
        );
    }
    if let Some(table) = inputs.tables.get(&address) {
        let mut targets = BTreeSet::new();
        for entry in &table.entries {
            budget.checkpoint()?;
            if !targets.contains(&entry.target) {
                budget.charge::<VirtualAddress>(0)?;
                targets.insert(entry.target);
                budget.charge::<ControlFlowEdge>(0)?;
                edges.push(
                    ControlFlowEdge::builder()
                        .source(address)
                        .target(entry.target)
                        .kind(EdgeKind::SwitchCase)
                        .build(),
                );
            }
        }
    }
    Ok(edges)
}
