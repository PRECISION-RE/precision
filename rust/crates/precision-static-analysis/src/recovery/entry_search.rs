use std::collections::BTreeSet;

use precision_binary_model::VirtualAddress;
use precision_cpp::{VirtualMethodSlot, VirtualTable};
use precision_decoder::Decoder;
use precision_loader::LoadedImage;
use precision_pass_host::{PassBudget, PassStop};

use super::discovery::{
    code_addresses::CodeAddressDiscovery,
    declared_imports,
    discovery_state::DiscoveryState,
    entry_discovery::{EntryDiscovery, PatternDiscoveryPhase},
    inner_blocks::InnerBlocks,
    jump_targets,
    recovered_code::RecoveredCode,
    routines::{BoundaryStrength, RoutineMemory, SwitchData},
    unreached_code,
};
use super::{flow_facts::FlowFacts, graph::graph_inputs::GraphInputs, seh::SehDiscovery};
use precision_resource_bounds::ResourceBound;

/// Looks for further entries each time the known ones have been followed to their end.
///
/// The addresses in data and in instructions come first, with the jumps out of a function.
/// The patterns of the bytes come next, once, then the routines that only their place tells.
/// The addresses with a weak boundary come last: the code of the others can show that they lie inside it.
/// A later search runs only when the earlier ones add nothing, so the strongest evidence decides first.
#[derive(Debug)]
pub(super) struct EntrySearch<'a> {
    inputs: SearchInputs<'a>,
    code_addresses: CodeAddressDiscovery,
    memory: RoutineMemory,
    pattern_phase: PatternDiscoveryPhase,
    rounds_left: u64,
}

#[bon::bon]
impl<'a> EntrySearch<'a> {
    #[builder]
    pub(super) fn new(
        image: &'a LoadedImage,
        bytes: &'a [u8],
        decoder: &'a dyn Decoder,
        flow_facts: FlowFacts<'a>,
        budget: &mut PassBudget<'_>,
    ) -> Result<Self, PassStop> {
        let resources = budget.context().resources();
        let instructions_per_byte = resources
            .identity_limit(ResourceBound::FunctionSearch)?
            .value();
        let rounds_left = resources
            .identity_limit(ResourceBound::FunctionSearchRounds)?
            .value();
        Ok(Self {
            inputs: SearchInputs {
                image,
                bytes,
                decoder,
                flow_facts,
                import_slots: declared_imports::collect(image, budget)?,
            },
            code_addresses: CodeAddressDiscovery::new(image, bytes, budget)?,
            memory: RoutineMemory::new(image, bytes, instructions_per_byte),
            pattern_phase: PatternDiscoveryPhase::Unscanned,
            rounds_left,
        })
    }

    /// Methods of `table` that are entries beside the recovered code of `state`.
    pub(super) fn methods(
        &mut self,
        table: &VirtualTable,
        state: &DiscoveryState,
        budget: &mut PassBudget<'_>,
    ) -> Result<Vec<VirtualMethodSlot>, PassStop> {
        super::object_tables::entries(
            table,
            &recovered_code(&self.inputs, state, &SwitchData::default()),
            &mut self.memory,
            budget,
        )
    }

    /// Where the limit of all readings stopped the searches, when it did.
    pub(super) const fn stopped_at(&self) -> Option<VirtualAddress> {
        self.memory.stopped_at()
    }

    /// Adds the entries of the first search that finds some; the frontier stays empty when none does.
    pub(super) fn advance(
        &mut self,
        state: &mut DiscoveryState,
        seh: &mut Option<SehDiscovery<'_>>,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), PassStop> {
        let Some(rounds_left) = self.rounds_left.checked_sub(1) else {
            // Without a declared entry, the first executable section is where the scan would start.
            let image = self.inputs.image;
            let position = state
                .seeds
                .keys()
                .next_back()
                .copied()
                .or_else(|| {
                    image
                        .sections()
                        .iter()
                        .find(|section| section.permissions().executable())
                        .map(|section| section.runtime_range().start())
                })
                .unwrap_or_else(|| image.image_base());
            self.memory.stop_at(position);
            return Ok(());
        };
        self.rounds_left = rounds_left;
        let switch_data = SwitchData::collect(
            self.inputs.image,
            self.inputs.bytes,
            &state.instructions,
            &state.seeds,
            &state.tables,
            &state.function_jumps,
            budget,
        )?;
        self.memory
            .convention
            .learn(&state.instructions, &state.seeds, budget)?;
        let code = recovered_code(&self.inputs, state, &switch_data);
        let blocks = InnerBlocks::new(code, &state.branch_sources, &state.tables);
        let refuted = self
            .code_addresses
            .refute_slots(&code, &blocks, &self.memory, budget)?;
        let inner_blocks = blocks.entries();
        state.withdraw_slots(refuted);
        state.withdraw(&inner_blocks);
        for block in inner_blocks {
            self.memory.refuse(block, budget)?;
        }
        let retained_entries = state.seeds.len();
        let code = recovered_code(&self.inputs, state, &switch_data);
        let mut discovered = self.code_addresses.collect(
            &code,
            BoundaryStrength::Strong,
            &mut self.memory,
            budget,
        )?;
        for (target, evidence) in jump_targets::collect(&code, &mut self.memory, budget)? {
            discovered.entry(target).or_default().extend(evidence);
        }
        state.admit(discovered, budget)?;
        if state.queue.is_empty() && self.pattern_phase == PatternDiscoveryPhase::Unscanned {
            self.scan_patterns(state, &switch_data, seh, budget)?;
        }
        if state.queue.is_empty() && self.pattern_phase == PatternDiscoveryPhase::ScopeRoots {
            state.release_patterns(budget)?;
            self.pattern_phase = PatternDiscoveryPhase::Released;
        }
        if state.queue.is_empty() {
            let discovered = unreached_code::collect(
                &recovered_code(&self.inputs, state, &switch_data),
                &mut self.memory,
                budget,
            )?;
            state.admit(discovered, budget)?;
        }
        if state.queue.is_empty() {
            let discovered = self.code_addresses.collect(
                &recovered_code(&self.inputs, state, &switch_data),
                BoundaryStrength::Weak,
                &mut self.memory,
                budget,
            )?;
            state.admit(discovered, budget)?;
        }
        // An address already decoded as a branch target adds no work to the queue.
        // In the last round there is no next search to check its new evidence.
        if state.queue.is_empty() && state.seeds.len() > retained_entries {
            let code = recovered_code(&self.inputs, state, &switch_data);
            let blocks = InnerBlocks::new(code, &state.branch_sources, &state.tables);
            state.withdraw(&blocks.entries());
        }
        Ok(())
    }

    /// Scans the bytes no instruction holds, and keeps the patterns until the frames among them are followed.
    fn scan_patterns(
        &mut self,
        state: &mut DiscoveryState,
        switch_data: &SwitchData,
        seh: &mut Option<SehDiscovery<'_>>,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), PassStop> {
        let discovered = EntryDiscovery {
            code: recovered_code(&self.inputs, state, switch_data),
        }
        .collect(&mut self.memory, budget)?;
        self.pattern_phase = PatternDiscoveryPhase::ScopeRoots;
        if let Some(seh) = seh {
            let registrations = seh.probe_entries(
                discovered.keys().copied(),
                &GraphInputs::builder()
                    .instructions(&state.instructions)
                    .seeds(&state.seeds)
                    .tables(&state.tables)
                    .flow_facts(self.inputs.flow_facts)
                    .build(),
                budget,
            )?;
            state.admit(registrations, budget)?;
        }
        for (&entry, &evidence) in &discovered {
            if state.attempted.contains(&entry) {
                state.admit_seed(entry, evidence, budget)?;
            } else if seh.as_ref().is_some_and(|seh| seh.registered(entry)) {
                state.enqueue(entry, budget)?;
            }
        }
        state.pattern_candidates = discovered;
        Ok(())
    }
}

/// What the searches read and never change.
#[derive(Debug)]
struct SearchInputs<'a> {
    image: &'a LoadedImage,
    bytes: &'a [u8],
    decoder: &'a dyn Decoder,
    flow_facts: FlowFacts<'a>,
    import_slots: BTreeSet<VirtualAddress>,
}

fn recovered_code<'a>(
    inputs: &'a SearchInputs<'_>,
    state: &'a DiscoveryState,
    switch_data: &'a SwitchData,
) -> RecoveredCode<'a> {
    RecoveredCode::builder()
        .image(inputs.image)
        .bytes(inputs.bytes)
        .decoder(inputs.decoder)
        .instructions(&state.instructions)
        .seeds(&state.seeds)
        .switch_data(switch_data)
        .import_slots(&inputs.import_slots)
        .flow_facts(inputs.flow_facts)
        .build()
}
