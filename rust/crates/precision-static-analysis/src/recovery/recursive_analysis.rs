use super::discovery::{
    discovery_state::DiscoveryState, metadata_coverage::MetadataCoverage, routines::SwitchData,
};
use super::entry_search::EntrySearch;
use super::graph::{graph_builder, graph_inputs::GraphInputs};
use super::switches::{BranchSources, TableRecovery};
use super::{
    flow_facts::FlowFacts,
    seeds::{self, Seeds},
};
use crate::NoReturnFunctions;
use crate::graph::{
    AnalysisDiagnostic, AnalysisDiagnosticKind, SeedEvidence, SeedOrigin, StaticAnalysis,
};
use bon::Builder;
use precision_binary_model::VirtualAddress;
use precision_decoder::{ControlFlow, DecodedInstruction, Decoder};
use precision_loader::LoadedImage;
use precision_pass_host::PassBudget;
use precision_pass_host::{Pass, PassContext, PassIdentity, PassStop};
use precision_resource_bounds::{BoundRole, ResourceBound};
use std::collections::{BTreeMap, BTreeSet};

/// Recursive discovery through typed decoder semantics, under the pass host's bounds.
#[derive(Debug, Builder)]
pub struct RecursiveAnalysis<'a> {
    identity: PassIdentity,
    decoder: &'a dyn Decoder,
    msvc_metadata: Option<&'a dyn precision_msvc::MsvcMetadata>,
    image: &'a LoadedImage,
    bytes: &'a [u8],
    #[builder(default)]
    additional_entries: &'a [VirtualAddress],
    #[builder(default = crate::DEFAULT_MINIMUM_STRING_CHARACTERS)]
    minimum_string_characters: u32,
    #[builder(into)]
    no_return_functions: Option<NoReturnFunctions<'a>>,
}

impl Pass for RecursiveAnalysis<'_> {
    type Output = StaticAnalysis;

    fn identity(&self) -> &PassIdentity {
        &self.identity
    }

    fn resource_declarations(&self) -> precision_resource_bounds::BoundDeclarations {
        Self::resource_declarations_for(self.msvc_metadata)
    }

    fn run(
        &self,
        context: &PassContext,
    ) -> Result<std::ops::ControlFlow<(), Self::Output>, PassStop> {
        self.run_with_budget(&mut PassBudget::new(context))
            .map(std::ops::ControlFlow::Continue)
    }
}

impl RecursiveAnalysis<'_> {
    /// Complete native recovery resource roles for the selected metadata provider.
    #[must_use]
    pub fn resource_declarations_for(
        metadata: Option<&dyn precision_msvc::MsvcMetadata>,
    ) -> precision_resource_bounds::BoundDeclarations {
        let mut declarations = PassBudget::resource_declarations();
        // Both limits can stop discovery with a usable, partial report, so each changes its cache key.
        declarations.declare(ResourceBound::FunctionSearch, BoundRole::Identity);
        declarations.declare(ResourceBound::FunctionSearchRounds, BoundRole::Identity);
        if let Some(metadata) = metadata {
            declarations.extend(&metadata.resource_declarations());
        }
        declarations
    }

    /// Recursive discovery charged to the caller's existing pass budget and deadline.
    ///
    /// # Errors
    /// Cooperative deadline or cumulative resource admission refusal.
    pub fn run_with_budget(&self, budget: &mut PassBudget<'_>) -> Result<StaticAnalysis, PassStop> {
        let flow_facts = FlowFacts::new(self.no_return_functions);
        let initializer_slots = super::discovery::declared_imports::named_slots(
            self.image,
            &super::discovery::initializer_discovery::INITIALIZER_IMPORT_NAMES,
            budget,
        )?;
        let mut inspected_initializer_calls = BTreeSet::new();
        let mut seh = match self.msvc_metadata {
            Some(provider) => super::seh::SehDiscovery::builder()
                .image(self.image)
                .bytes(self.bytes)
                .decoder(self.decoder)
                .provider(provider)
                .budget(budget)
                .build()?,
            None => None,
        };
        let mut seeds = seeds::collect(self.image, self.bytes, self.additional_entries, budget)?;
        let mut search = EntrySearch::builder()
            .image(self.image)
            .bytes(self.bytes)
            .decoder(self.decoder)
            .flow_facts(flow_facts)
            .budget(budget)
            .build()?;
        let mut metadata = self.metadata_seeds(&mut seeds, &mut search, budget)?;
        let mut state = DiscoveryState::builder()
            .queue(seeds::entry_addresses(&seeds, budget)?)
            .declared_entries(seeds::entry_addresses(&seeds, budget)?)
            .seeds(seeds)
            .build();
        loop {
            self.walk_queue(&mut state, &mut metadata, &mut search, flow_facts, budget)?;
            self.discover_initializers(
                &mut state,
                &initializer_slots,
                &mut inspected_initializer_calls,
                budget,
            )?;
            self.discover_switch_targets(&mut state, flow_facts, budget)?;
            if let Some(seh) = &mut seh {
                let discovered = seh.collect(
                    &GraphInputs::builder()
                        .instructions(&state.instructions)
                        .seeds(&state.seeds)
                        .tables(&state.tables)
                        .flow_facts(flow_facts)
                        .build(),
                    budget,
                )?;
                state.admit(discovered, budget)?;
            }
            if state.queue.is_empty() {
                state.function_jumps = self
                    .switches(
                        &state.instructions,
                        &state.seeds,
                        &state.branch_sources,
                        flow_facts,
                    )
                    .settle(&mut state.tables, budget)?;
                search.advance(&mut state, &mut seh, budget)?;
            }
            if state.queue.is_empty() {
                break;
            }
        }
        if let Some(seh) = seh {
            seh.finish(&mut metadata);
        }
        let reached = super::switches::retain_reachable(
            &state.declared_entries,
            &mut state.instructions,
            &mut state.seeds,
            &state.tables,
            flow_facts,
            budget,
        )?;
        state
            .diagnostics
            .retain(|diagnostic| reached.contains(&diagnostic.address));
        if let Some(address) = search.stopped_at() {
            diagnostic(
                &mut state.diagnostics,
                address,
                AnalysisDiagnosticKind::RoutineSearchStopped,
                budget,
            )?;
        }
        let analysis = self.build_analysis(
            &state.instructions,
            &state.seeds,
            state.tables,
            &state.function_jumps,
            state.diagnostics,
            budget,
        )?;
        attach_metadata(analysis, metadata, &state.instructions, budget)
    }
}

fn attach_metadata(
    mut analysis: StaticAnalysis,
    mut metadata: precision_msvc::MsvcMetadataRecovery,
    instructions: &BTreeMap<VirtualAddress, DecodedInstruction>,
    budget: &PassBudget<'_>,
) -> Result<StaticAnalysis, PassStop> {
    super::object_tables::retain_unclaimed(
        &mut metadata.virtual_tables,
        instructions,
        &analysis.jump_tables,
    );
    super::object_tables::mark_rooted(&mut metadata.virtual_tables, instructions, budget)?;
    metadata.virtual_tables.sort_by_key(|table| table.address);
    analysis.classes = metadata.classes;
    analysis.exception_functions = metadata.exception_functions;
    analysis.throw_infos = metadata.throw_infos;
    analysis.virtual_tables = metadata.virtual_tables;
    analysis.metadata_diagnostics = metadata.diagnostics;
    analysis.seh_functions = metadata.seh_functions;
    analysis.seh_registrations = metadata.seh_registrations;
    analysis.seh_diagnostics = metadata.seh_diagnostics;
    Ok(analysis)
}

impl RecursiveAnalysis<'_> {
    fn walk_queue(
        &self,
        state: &mut DiscoveryState,
        metadata: &mut precision_msvc::MsvcMetadataRecovery,
        search: &mut EntrySearch<'_>,
        flow_facts: FlowFacts<'_>,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), PassStop> {
        while let Some(address) = state.queue.pop_first() {
            if let Some(evidence) = state.pattern_candidates.remove(&address) {
                if !state.seeds.contains_key(&address)
                    && super::discovery::instruction_coverage::contains_interior(
                        &state.instructions,
                        address,
                    )
                {
                    continue;
                }
                state.admit_seed(address, evidence, budget)?;
            }
            if state.attempted.contains(&address) {
                continue;
            }
            budget.charge::<VirtualAddress>(0)?;
            state.attempted.insert(address);
            let Some((instruction, next)) =
                self.decode_at(address, &mut state.diagnostics, budget)?
            else {
                continue;
            };
            if let Some(table) = super::object_tables::observe(
                self.image,
                self.bytes,
                address,
                &instruction,
                &mut metadata.virtual_tables,
                budget,
            )? {
                let methods = search.methods(table, state, budget)?;
                for method in methods {
                    state.admit_seed(
                        method.target,
                        SeedEvidence::builder()
                            .origin(SeedOrigin::VirtualTable)
                            .source(method.slot)
                            .build(),
                        budget,
                    )?;
                    state.enqueue(method.target, budget)?;
                }
            }
            if let Some(flow) = instruction.control_flow() {
                state.branch_sources.record(address, flow, budget)?;
                if let Some(target) = flow.direct_target() {
                    // A call of the next instruction only reads the address of the code.
                    if matches!(flow, ControlFlow::DirectCall(_))
                        && target != next
                        && self.image.mapped_bytes_at(self.bytes, target).is_some()
                    {
                        seeds::insert(
                            &mut state.seeds,
                            target,
                            SeedOrigin::DirectCall,
                            Some(address),
                            budget,
                        )?;
                    }
                    state.enqueue(target, budget)?;
                }
                if flow_facts.has_fallthrough(flow) {
                    state.enqueue(next, budget)?;
                }
            } else {
                diagnostic(
                    &mut state.diagnostics,
                    address,
                    AnalysisDiagnosticKind::MissingSemantics,
                    budget,
                )?;
            }
            let payload = instruction_payload(&instruction);
            budget.charge::<DecodedInstruction>(payload)?;
            state.instructions.insert(address, instruction);
        }
        Ok(())
    }

    fn switches<'a>(
        &'a self,
        instructions: &'a BTreeMap<VirtualAddress, DecodedInstruction>,
        seeds: &'a Seeds,
        branch_sources: &'a BranchSources,
        flow_facts: FlowFacts<'a>,
    ) -> TableRecovery<'a> {
        TableRecovery::builder()
            .image(self.image)
            .bytes(self.bytes)
            .instructions(instructions)
            .seeds(seeds)
            .branch_sources(branch_sources)
            .flow_facts(flow_facts)
            .build()
    }

    /// Finds the tables of the switches decoded so far, and follows the cases of each.
    fn discover_switch_targets(
        &self,
        state: &mut DiscoveryState,
        flow_facts: FlowFacts<'_>,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), PassStop> {
        self.switches(
            &state.instructions,
            &state.seeds,
            &state.branch_sources,
            flow_facts,
        )
        .extend(&mut state.tables, budget)?;
        let cases: BTreeSet<_> = state
            .tables
            .values()
            .flat_map(|table| &table.entries)
            .map(|entry| entry.target)
            .collect();
        for case in cases {
            state.enqueue(case, budget)?;
        }
        Ok(())
    }

    fn discover_initializers(
        &self,
        state: &mut DiscoveryState,
        import_slots: &BTreeSet<VirtualAddress>,
        inspected_calls: &mut BTreeSet<VirtualAddress>,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), PassStop> {
        let discovered = super::discovery::initializer_discovery::InitializerDiscovery::builder()
            .image(self.image)
            .bytes(self.bytes)
            .instructions(&state.instructions)
            .seeds(&state.seeds)
            .import_slots(import_slots)
            .build()
            .collect(inspected_calls, budget)?;
        state.admit(discovered, budget)
    }

    fn build_analysis(
        &self,
        instructions: &BTreeMap<VirtualAddress, DecodedInstruction>,
        seeds: &seeds::Seeds,
        tables: BTreeMap<VirtualAddress, crate::graph::JumpTable>,
        function_jumps: &BTreeSet<VirtualAddress>,
        diagnostics: Vec<AnalysisDiagnostic>,
        budget: &mut PassBudget<'_>,
    ) -> Result<StaticAnalysis, PassStop> {
        let switch_data = SwitchData::collect(
            self.image,
            self.bytes,
            instructions,
            seeds,
            &tables,
            function_jumps,
            budget,
        )?;
        let metadata = MetadataCoverage::collect(self.image, budget)?;
        let referenced = super::strings::recover(
            self.image,
            self.bytes,
            instructions,
            &super::strings::TextEvidence::builder()
                .image(self.image)
                .bytes(self.bytes)
                .instructions(instructions)
                .switch_data(&switch_data)
                .metadata(&metadata)
                .build(),
            self.minimum_string_characters,
            budget,
        )?;
        let mut analysis = graph_builder::build(
            GraphInputs::builder()
                .instructions(instructions)
                .seeds(seeds)
                .tables(&tables)
                .flow_facts(FlowFacts::new(self.no_return_functions))
                .build(),
            self.image,
            diagnostics,
            budget,
        )?;
        analysis.data_references = referenced.references;
        analysis.strings = referenced.strings;
        analysis.refused_string_count = referenced.refused_strings;
        analysis.jump_tables = tables
            .into_values()
            .filter(|table| instructions.contains_key(&table.dispatch))
            .collect();
        Ok(analysis)
    }

    fn metadata_seeds(
        &self,
        seeds: &mut seeds::Seeds,
        search: &mut EntrySearch<'_>,
        budget: &mut PassBudget<'_>,
    ) -> Result<precision_msvc::MsvcMetadataRecovery, PassStop> {
        let mut metadata = match self.msvc_metadata {
            Some(provider) => provider.recover(self.image, self.bytes, budget)?,
            None => precision_msvc::MsvcMetadataRecovery::default(),
        };
        if let Some(provider) = self.msvc_metadata {
            super::exception_tables::recover(
                self.image,
                self.bytes,
                self.decoder,
                provider,
                &mut metadata,
                budget,
            )?;
            for function in &metadata.exception_functions {
                for (target, source) in function
                    .unwind
                    .iter()
                    .filter_map(|entry| entry.action.map(|target| (target, entry.descriptor)))
                    .chain(
                        function
                            .tries
                            .iter()
                            .flat_map(|region| &region.catches)
                            .filter_map(|entry| {
                                entry.handler.map(|target| (target, entry.descriptor))
                            }),
                    )
                {
                    seeds::insert(
                        seeds,
                        target,
                        SeedOrigin::CxxException,
                        Some(source),
                        budget,
                    )?;
                }
            }
        }
        metadata.virtual_tables = super::object_tables::recover(
            self.image,
            self.bytes,
            self.decoder,
            metadata.virtual_tables,
            budget,
        )?;
        let nothing_recovered = DiscoveryState::builder()
            .seeds(Seeds::new())
            .queue(BTreeSet::new())
            .declared_entries(BTreeSet::new())
            .build();
        for table in &metadata.virtual_tables {
            let methods = search.methods(table, &nothing_recovered, budget)?;
            for method in &methods {
                seeds::insert(
                    seeds,
                    method.target,
                    SeedOrigin::VirtualTable,
                    Some(method.slot),
                    budget,
                )?;
            }
        }
        Ok(metadata)
    }

    fn decode_at(
        &self,
        address: VirtualAddress,
        diagnostics: &mut Vec<AnalysisDiagnostic>,
        budget: &mut PassBudget<'_>,
    ) -> Result<Option<(DecodedInstruction, VirtualAddress)>, PassStop> {
        let Some(bytes) = recovery_bytes(self.image, self.bytes, address, diagnostics, budget)?
        else {
            return Ok(None);
        };
        let instruction = match self.decoder.decode(bytes, address) {
            Ok(instruction) => instruction,
            Err(error) => {
                diagnostic(
                    diagnostics,
                    address,
                    AnalysisDiagnosticKind::Decode(error),
                    budget,
                )?;
                return Ok(None);
            }
        };
        let length = instruction.length().get();
        if usize::from(length) > bytes.len() {
            diagnostic(
                diagnostics,
                address,
                AnalysisDiagnosticKind::InvalidLength,
                budget,
            )?;
            return Ok(None);
        }
        let Some(next) = address
            .get()
            .checked_add(u64::from(length))
            .map(VirtualAddress::new)
        else {
            diagnostic(
                diagnostics,
                address,
                AnalysisDiagnosticKind::AddressOverflow,
                budget,
            )?;
            return Ok(None);
        };
        Ok(Some((instruction, next)))
    }
}

fn recovery_bytes<'a>(
    image: &LoadedImage,
    bytes: &'a [u8],
    address: VirtualAddress,
    diagnostics: &mut Vec<AnalysisDiagnostic>,
    budget: &mut PassBudget<'_>,
) -> Result<Option<&'a [u8]>, PassStop> {
    let mapped = image.mapped_bytes_at(bytes, address);
    let missing = if mapped.is_none() {
        Some(AnalysisDiagnosticKind::Unmapped)
    } else if image.executable_bytes_at(bytes, address).is_none() {
        Some(AnalysisDiagnosticKind::NonExecutable)
    } else {
        None
    };
    if let Some(kind) = missing {
        diagnostic(diagnostics, address, kind, budget)?;
    }
    Ok(mapped)
}

fn instruction_payload(instruction: &DecodedInstruction) -> usize {
    instruction
        .mnemonic()
        .as_str()
        .len()
        .saturating_add(size_of_val(instruction.address_operands()))
        .saturating_add(
            instruction
                .operands()
                .iter()
                .map(|operand| operand.text().len().saturating_add(size_of_val(operand)))
                .sum::<usize>(),
        )
}

pub(super) fn diagnostic(
    diagnostics: &mut Vec<AnalysisDiagnostic>,
    address: VirtualAddress,
    kind: AnalysisDiagnosticKind,
    budget: &mut PassBudget<'_>,
) -> Result<(), PassStop> {
    budget.charge::<AnalysisDiagnostic>(0)?;
    diagnostics.push(
        AnalysisDiagnostic::builder()
            .address(address)
            .kind(kind)
            .build(),
    );
    Ok(())
}
