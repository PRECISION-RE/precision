use super::super::graph::{graph_inputs::GraphInputs, instruction_graph};
use super::super::transfer_resolver::TransferResolver;
use crate::TransferDestination;
use precision_binary_model::{VirtualAddress, X86Register32};
use precision_decoder::ControlFlow;
use precision_msvc::{Seh4Registration, SehHandlerCall, SehStateWrite};
use precision_pass_host::{PassBudget, PassStop};
use std::collections::BTreeSet;

pub(super) fn state_writes(
    registration: Seh4Registration,
    inputs: &GraphInputs<'_>,
    budget: &mut PassBudget<'_>,
) -> Result<Vec<SehStateWrite>, PassStop> {
    let members = instruction_graph::members_from(
        registration.entry,
        registration.instruction,
        inputs,
        budget,
    )?;
    let mut writes = Vec::new();
    for address in members {
        budget.checkpoint()?;
        let Some(store) = inputs
            .instructions
            .get(&address)
            .and_then(|instruction| instruction.typed().memory_immediate_store())
            .filter(|store| {
                store.base == X86Register32::Ebp
                    && store.displacement == registration.try_level_displacement
            })
        else {
            continue;
        };
        budget.charge::<SehStateWrite>(0)?;
        writes.push(
            SehStateWrite::builder()
                .instruction(address)
                .state(store.value.cast_signed())
                .build(),
        );
    }
    Ok(writes)
}

pub(super) fn handler_calls(
    registration: Seh4Registration,
    inputs: &GraphInputs<'_>,
    imports: &BTreeSet<VirtualAddress>,
    resolver: &TransferResolver<'_>,
    budget: &mut PassBudget<'_>,
) -> Result<Vec<SehHandlerCall>, PassStop> {
    let members = instruction_graph::members(registration.handler, inputs, budget)?;
    let mut calls = Vec::new();
    for address in members {
        budget.checkpoint()?;
        if !inputs
            .instructions
            .get(&address)
            .is_some_and(|instruction| {
                matches!(
                    instruction.control_flow(),
                    Some(ControlFlow::DirectCall(_) | ControlFlow::IndirectCall(_))
                )
            })
        {
            continue;
        }
        let Some(resolution) = resolver.resolve(address, budget)? else {
            continue;
        };
        let TransferDestination::ImportSlot(slot) = resolution.destination else {
            continue;
        };
        if imports.contains(&slot) {
            budget.charge::<SehHandlerCall>(0)?;
            calls.push(
                SehHandlerCall::builder()
                    .instruction(address)
                    .import_slot(slot)
                    .build(),
            );
        }
    }
    Ok(calls)
}
