use super::super::discovery::{
    entry_admission::EntryAdmission, metadata_coverage::MetadataCoverage,
};
use super::super::graph::graph_inputs::GraphInputs;
use super::super::{
    seeds::{self, Seeds},
    transfer_resolver::TransferResolver,
};
use super::observations;
use crate::SeedOrigin;
use precision_binary_model::VirtualAddress;
use precision_decoder::Decoder;
use precision_loader::LoadedImage;
use precision_msvc::{
    MsvcMetadata, MsvcMetadataRecovery, SEH4_TOPMOST_TRY_LEVEL, Seh4Function, Seh4Registration,
    Seh4ScopeRequest, SehMetadataDiagnostic, SehRecoveryError, SehScopeError,
    probe_seh4_registration,
};
use precision_pass_host::{PassBudget, PassStop};
use std::collections::{BTreeMap, BTreeSet};

/// Deduplicated frame hypotheses and scope observations of one original discovery run.
#[derive(Debug)]
pub(in crate::recovery) struct SehDiscovery<'a> {
    image: &'a LoadedImage,
    bytes: &'a [u8],
    decoder: &'a dyn Decoder,
    provider: &'a dyn MsvcMetadata,
    common_imports: BTreeSet<VirtualAddress>,
    metadata: MetadataCoverage,
    inspected: BTreeSet<VirtualAddress>,
    registrations: BTreeMap<VirtualAddress, Seh4Registration>,
    functions: BTreeMap<VirtualAddress, Seh4Function>,
    refused: BTreeSet<VirtualAddress>,
    diagnostics: Vec<SehMetadataDiagnostic>,
}

#[bon::bon]
impl<'a> SehDiscovery<'a> {
    #[builder]
    pub(in crate::recovery) fn new(
        image: &'a LoadedImage,
        bytes: &'a [u8],
        decoder: &'a dyn Decoder,
        provider: &'a dyn MsvcMetadata,
        budget: &mut PassBudget<'_>,
    ) -> Result<Option<Self>, PassStop> {
        let common_imports = super::super::discovery::declared_imports::named_slots(
            image,
            &super::constants::EXCEPT_HANDLER4_COMMON_IMPORT,
            budget,
        )?;
        if common_imports.is_empty() {
            return Ok(None);
        }
        let metadata = MetadataCoverage::collect(image, budget)?;
        Ok(Some(Self {
            image,
            bytes,
            decoder,
            provider,
            common_imports,
            metadata,
            inspected: BTreeSet::new(),
            registrations: BTreeMap::new(),
            functions: BTreeMap::new(),
            refused: BTreeSet::new(),
            diagnostics: Vec::new(),
        }))
    }

    pub(in crate::recovery) fn collect(
        &mut self,
        inputs: &GraphInputs<'_>,
        budget: &mut PassBudget<'_>,
    ) -> Result<Seeds, PassStop> {
        let mut discovered = self.probe_entries(inputs.seeds.keys().copied(), inputs, budget)?;
        let admission = EntryAdmission::builder()
            .image(self.image)
            .bytes(self.bytes)
            .instructions(inputs.instructions)
            .seeds(inputs.seeds)
            .metadata(&self.metadata)
            .build();
        let resolver = TransferResolver::builder()
            .instructions(inputs.instructions)
            .image(self.image)
            .budget(budget)
            .build()?;
        for (&entry, &registration) in &self.registrations {
            budget.checkpoint()?;
            if self.refused.contains(&entry) {
                continue;
            }
            let calls = observations::handler_calls(
                registration,
                inputs,
                &self.common_imports,
                &resolver,
                budget,
            )?;
            if calls.is_empty() {
                continue;
            }
            let writes = observations::state_writes(registration, inputs, budget)?;
            if self.functions.get(&entry).is_some_and(|function| {
                function.state_writes == writes && function.handler_calls == calls
            }) {
                continue;
            }
            let recovered = self.recover_scope(registration, &writes, budget);
            match recovered {
                Ok(Some(table)) => {
                    for record in &table.records {
                        for target in [record.filter, record.handler].into_iter().flatten() {
                            if admission.permits(target)
                                && (inputs.seeds.contains_key(&target)
                                    || !table.contains_metadata_address(target))
                            {
                                seeds::insert(
                                    &mut discovered,
                                    target,
                                    SeedOrigin::SehScope,
                                    Some(table.descriptor),
                                    budget,
                                )?;
                            }
                        }
                    }
                    budget.charge::<Seh4Function>(size_of::<Seh4Function>())?;
                    self.functions.insert(
                        entry,
                        Seh4Function::builder()
                            .registration(registration)
                            .table(table)
                            .state_writes(writes)
                            .handler_calls(calls)
                            .build(),
                    );
                }
                Ok(None) => {
                    budget.charge::<VirtualAddress>(0)?;
                    self.refused.insert(entry);
                }
                Err(SehRecoveryError::Metadata(cause)) => {
                    let payload = match &cause {
                        SehScopeError::Mapping(error) => {
                            crate::admission::metadata_error_payload(error)
                        }
                        _ => 0,
                    };
                    budget.charge::<SehMetadataDiagnostic>(payload)?;
                    self.diagnostics.push(
                        SehMetadataDiagnostic::builder()
                            .registration(registration)
                            .cause(cause)
                            .state_writes(writes)
                            .handler_calls(calls)
                            .build(),
                    );
                    budget.charge::<VirtualAddress>(0)?;
                    self.refused.insert(entry);
                }
                Err(SehRecoveryError::Stop(stop)) => return Err(stop),
            }
        }
        Ok(discovered)
    }

    fn recover_scope(
        &self,
        registration: Seh4Registration,
        writes: &[precision_msvc::SehStateWrite],
        budget: &mut PassBudget<'_>,
    ) -> Result<Option<precision_msvc::Seh4ScopeTable>, SehRecoveryError> {
        if let Some(invalid) = writes
            .iter()
            .find(|write| write.state < 0 && write.state != SEH4_TOPMOST_TRY_LEVEL)
        {
            return Err(SehScopeError::InvalidTryLevel {
                instruction: invalid.instruction,
                level: invalid.state,
            }
            .into());
        }
        let mut states = BTreeSet::new();
        for write in writes {
            if let Ok(state) = u32::try_from(write.state)
                && !states.contains(&state)
            {
                budget.charge::<u32>(size_of::<u32>())?;
                states.insert(state);
            }
        }
        let states: Vec<_> = states.into_iter().collect();
        let request = Seh4ScopeRequest::builder()
            .descriptor(registration.descriptor)
            .observed_states(&states)
            .build();
        self.provider
            .recover_seh4(self.image, self.bytes, &request, budget)
    }

    pub(in crate::recovery) fn registered(&self, entry: VirtualAddress) -> bool {
        self.registrations.contains_key(&entry)
    }

    pub(in crate::recovery) fn probe_entries(
        &mut self,
        entries: impl Iterator<Item = VirtualAddress>,
        inputs: &GraphInputs<'_>,
        budget: &mut PassBudget<'_>,
    ) -> Result<Seeds, PassStop> {
        let mut discovered = Seeds::new();
        let admission = EntryAdmission::builder()
            .image(self.image)
            .bytes(self.bytes)
            .instructions(inputs.instructions)
            .seeds(inputs.seeds)
            .metadata(&self.metadata)
            .build();
        for entry in entries {
            budget.checkpoint()?;
            if self.inspected.contains(&entry) {
                continue;
            }
            budget.charge::<VirtualAddress>(0)?;
            self.inspected.insert(entry);
            if let Some(registration) =
                probe_seh4_registration(self.image, self.bytes, self.decoder, entry, budget)?
            {
                budget.charge_payload(size_of::<Seh4Registration>())?;
                self.registrations.insert(entry, registration);
                if registration.handler.get() != 0 && admission.permits(registration.handler) {
                    seeds::insert(
                        &mut discovered,
                        registration.handler,
                        SeedOrigin::SehRegistration,
                        Some(registration.instruction),
                        budget,
                    )?;
                }
            }
        }
        Ok(discovered)
    }

    pub(in crate::recovery) fn finish(mut self, metadata: &mut MsvcMetadataRecovery) {
        self.diagnostics
            .sort_unstable_by_key(|diagnostic| diagnostic.registration.entry);
        metadata.seh_registrations = self.registrations.into_values().collect();
        metadata.seh_functions = self.functions.into_values().collect();
        metadata.seh_diagnostics = self.diagnostics;
    }
}
