use connectrpc::ConnectError;
use precision_contract::precision::analysis::v1 as wire;
use precision_contract::precision::analysis::v1::__buffa::oneof::{
    decoder_verdict, exported_symbol, imported_symbol,
};
use precision_disassembly::{
    ComparisonReport, DecoderVerdict, Disagreement, ExplanationClass, InstructionLine, TokenLegend,
};
use precision_loader::{
    ExportTable, ExportTarget, ExportedSymbol, ImportKind, ImportedModule, ImportedSymbol,
    LoadConfiguration, LoadedImage, Machine, Relocation, RelocationKind, SafeSehTable, Section,
    TlsDirectory,
};
use precision_operations::DecoderComparisonResult;
use precision_pass_host::{PassBudget, PassStop};

use super::resource_failure;

/// The mapping of what the loader and the decoders read to the messages of the analysis package.
///
/// No arm of a match here is a wildcard: a variant added to a domain type does not compile until it is mapped.
#[derive(Debug, Clone, Copy)]
pub struct AnalysisMapping;

#[cfg(test)]
mod import_descriptor_tests;

impl AnalysisMapping {
    /// What loading an input gave.
    #[must_use]
    pub fn loaded(image: &LoadedImage) -> wire::LoadInputResponse {
        let (machine, other_machine) = Self::machine(image.machine());
        let base = image.image_base().get();
        wire::LoadInputResponse {
            input: image.identity().to_string(),
            machine: machine.into(),
            other_machine,
            image_base: base,
            entry_point: image
                .entry_point()
                .map(|relative| base.saturating_add(u64::from(relative.get()))),
            section_count: Self::count32(image.sections().len()),
            imported_module_count: Self::count32(image.imports().len()),
            relocation_count: image.relocations().len() as u64,
            ..wire::LoadInputResponse::default()
        }
    }

    /// The sections of an image.
    #[must_use]
    pub fn sections(image: &LoadedImage) -> wire::ListSectionsResponse {
        wire::ListSectionsResponse {
            sections: image.sections().iter().map(Self::section).collect(),
            ..wire::ListSectionsResponse::default()
        }
    }

    /// The imports of an image.
    #[must_use]
    pub fn imports(image: &LoadedImage) -> wire::ListImportsResponse {
        wire::ListImportsResponse {
            modules: image.imports().iter().map(Self::imported_module).collect(),
            ..wire::ListImportsResponse::default()
        }
    }

    /// The exports of an image.
    #[must_use]
    pub fn exports(image: &LoadedImage) -> wire::ListExportsResponse {
        wire::ListExportsResponse {
            table: image.exports().map(Self::export_table).into(),
            ..wire::ListExportsResponse::default()
        }
    }

    /// The relocations of an image.
    #[must_use]
    pub fn relocations(image: &LoadedImage) -> wire::ListRelocationsResponse {
        wire::ListRelocationsResponse {
            relocations: image
                .relocations()
                .iter()
                .map(|r| Self::relocation(*r))
                .collect(),
            ..wire::ListRelocationsResponse::default()
        }
    }

    /// The thread-local storage directory of an image.
    #[must_use]
    pub fn tls(image: &LoadedImage) -> wire::GetTlsDirectoryResponse {
        wire::GetTlsDirectoryResponse {
            directory: image.tls().map(Self::tls_directory).into(),
            ..wire::GetTlsDirectoryResponse::default()
        }
    }

    /// The load configuration of an image.
    #[must_use]
    pub fn load_configuration(image: &LoadedImage) -> wire::GetLoadConfigurationResponse {
        wire::GetLoadConfigurationResponse {
            configuration: image.load_configuration().map(Self::configuration).into(),
            ..wire::GetLoadConfigurationResponse::default()
        }
    }

    /// One instruction as every answer that shows code writes it, charged to the page budget.
    ///
    /// # Errors
    ///
    /// `resource_exhausted` above the memory of the request, and `internal` for tokens that cannot be encoded.
    pub(crate) fn instruction(
        line: &InstructionLine,
        budget: &mut PassBudget<'_>,
    ) -> Result<wire::InstructionLine, ConnectError> {
        budget
            .charge_storage::<wire::InstructionLine>(
                line.bytes().len() + line.text().len() + size_of_val(line.tokens()),
            )
            .map_err(resource_failure)?;
        let tokens = line.relative_tokens().map_err(|source| {
            ConnectError::internal("instruction tokens cannot be encoded").with_source(source)
        })?;
        Ok(wire::InstructionLine {
            address: line.address().get(),
            bytes: line.bytes().to_vec(),
            text: line.text().to_owned(),
            tokens,
            ..wire::InstructionLine::default()
        })
    }

    /// The names the token type and modifier indexes of an instruction stand for.
    pub(crate) fn legend() -> wire::TokenLegend {
        wire::TokenLegend {
            token_types: TokenLegend::token_types()
                .into_iter()
                .map(str::to_owned)
                .collect(),
            token_modifiers: TokenLegend::token_modifiers()
                .into_iter()
                .map(str::to_owned)
                .collect(),
            ..wire::TokenLegend::default()
        }
    }

    /// Projects the complete comparison while charging coexisting retained wire storage.
    ///
    /// # Errors
    ///
    /// [`PassStop`] when the cumulative memory or cooperative deadline is exhausted.
    pub fn comparison(
        result: DecoderComparisonResult,
        budget: &mut PassBudget<'_>,
    ) -> Result<wire::CompareDecodersResponse, PassStop> {
        let report = result.report();
        budget.charge_payload(size_of::<wire::CompareDecodersResponse>())?;
        budget.charge_payload(result.primary_decoder().len())?;
        budget.charge_payload(result.secondary_decoder().len())?;
        let mut disagreements = Vec::new();
        for disagreement in report.disagreements() {
            disagreements.push(Self::disagreement(disagreement, budget)?);
        }
        let counts = Self::counts(report, budget)?;
        budget.checkpoint()?;
        let response = wire::CompareDecodersResponse {
            primary_decoder: result.primary_decoder().to_owned(),
            secondary_decoder: result.secondary_decoder().to_owned(),
            positions: report.positions(),
            disagreements,
            counts,
            ..wire::CompareDecodersResponse::default()
        };
        drop(result);
        Ok(response)
    }

    fn machine(machine: Machine) -> (wire::Machine, Option<u32>) {
        match machine {
            Machine::I386 => (wire::Machine::MACHINE_I386, None),
            Machine::Other(number) => (wire::Machine::MACHINE_OTHER, Some(u32::from(number))),
        }
    }

    fn count32(count: usize) -> u32 {
        u32::try_from(count).unwrap_or(u32::MAX)
    }

    fn section(section: &Section) -> wire::Section {
        let runtime = section.runtime_range();
        let file = section.file_range();
        let permissions = section.permissions();
        wire::Section {
            name: section.name().as_str().to_owned(),
            start_address: runtime.start().get(),
            runtime_length: runtime.length(),
            file_offset: file.map(|range| range.start().get()),
            file_length: file.map(|range| range.length()),
            readable: permissions.readable(),
            writable: permissions.writable(),
            executable: permissions.executable(),
            ..wire::Section::default()
        }
    }

    fn imported_module(module: &ImportedModule) -> wire::ImportedModule {
        wire::ImportedModule {
            name: module.name().to_owned(),
            symbols: module.symbols().iter().map(Self::imported_symbol).collect(),
            descriptor_address: module.descriptor_range().map(|range| range.start().get()),
            descriptor_length: module.descriptor_range().map(|range| range.length()),
            ..wire::ImportedModule::default()
        }
    }

    fn imported_symbol(symbol: &ImportedSymbol) -> wire::ImportedSymbol {
        let (kind, hint) = match symbol.kind() {
            ImportKind::ByName { hint, name } => (
                imported_symbol::Kind::Name(name.clone()),
                Some(u32::from(*hint)),
            ),
            ImportKind::ByOrdinal(ordinal) => {
                (imported_symbol::Kind::Ordinal(u32::from(*ordinal)), None)
            }
        };
        wire::ImportedSymbol {
            kind: Some(kind),
            hint,
            slot: symbol.slot().get(),
            ..wire::ImportedSymbol::default()
        }
    }

    fn export_table(table: &ExportTable) -> wire::ExportTable {
        wire::ExportTable {
            module_name: table.module_name().to_owned(),
            ordinal_base: table.ordinal_base(),
            symbols: table.symbols().iter().map(Self::exported_symbol).collect(),
            ..wire::ExportTable::default()
        }
    }

    fn exported_symbol(symbol: &ExportedSymbol) -> wire::ExportedSymbol {
        let target = match symbol.target() {
            ExportTarget::Address(address) => exported_symbol::Target::Address(address.get()),
            ExportTarget::Forwarder(name) => exported_symbol::Target::Forwarder(name.clone()),
        };
        wire::ExportedSymbol {
            ordinal: symbol.ordinal(),
            name: symbol.name().map(str::to_owned),
            target: Some(target),
            ..wire::ExportedSymbol::default()
        }
    }

    fn relocation(relocation: Relocation) -> wire::Relocation {
        let (kind, other) = match relocation.kind() {
            RelocationKind::High => (wire::RelocationKind::RELOCATION_KIND_HIGH, None),
            RelocationKind::Low => (wire::RelocationKind::RELOCATION_KIND_LOW, None),
            RelocationKind::HighLow => (wire::RelocationKind::RELOCATION_KIND_HIGH_LOW, None),
            RelocationKind::Dir64 => (wire::RelocationKind::RELOCATION_KIND_DIR64, None),
            RelocationKind::Other(number) => (
                wire::RelocationKind::RELOCATION_KIND_OTHER,
                Some(u32::from(number)),
            ),
        };
        wire::Relocation {
            address: relocation.address().get(),
            kind: kind.into(),
            other_kind: other,
            ..wire::Relocation::default()
        }
    }

    fn tls_directory(directory: &TlsDirectory) -> wire::TlsDirectory {
        wire::TlsDirectory {
            raw_data_start: directory.raw_data_start().get(),
            raw_data_end: directory.raw_data_end().get(),
            index_address: directory.index_address().get(),
            zero_fill_size: directory.zero_fill_size(),
            characteristics: directory.characteristics(),
            callbacks: directory
                .callbacks()
                .iter()
                .map(|callback| callback.get())
                .collect(),
            ..wire::TlsDirectory::default()
        }
    }

    fn configuration(configuration: &LoadConfiguration) -> wire::LoadConfiguration {
        wire::LoadConfiguration {
            declared_size: configuration.declared_size(),
            values: configuration
                .values()
                .iter()
                .map(|value| wire::LoadConfigurationValue {
                    field: value.field().name().to_owned(),
                    value: value.value(),
                    ..wire::LoadConfigurationValue::default()
                })
                .collect(),
            safe_seh_table: configuration.safe_seh_table().map(Self::safe_seh).into(),
            ..wire::LoadConfiguration::default()
        }
    }

    fn safe_seh(table: &SafeSehTable) -> wire::SafeSehTable {
        wire::SafeSehTable {
            address: table.address().get(),
            handlers: table
                .handlers()
                .iter()
                .map(|handler| handler.get())
                .collect(),
            ..wire::SafeSehTable::default()
        }
    }

    fn disagreement(
        disagreement: &Disagreement,
        budget: &mut PassBudget<'_>,
    ) -> Result<wire::Disagreement, PassStop> {
        budget.charge_storage::<wire::Disagreement>(disagreement.bytes().len())?;
        let primary = Self::verdict(disagreement.primary(), budget)?;
        let secondary = Self::verdict(disagreement.secondary(), budget)?;
        Ok(wire::Disagreement {
            address: disagreement.address().get(),
            instruction_bytes: disagreement.bytes().to_vec(),
            primary: primary.into(),
            secondary: secondary.into(),
            explanation: Self::explanation(disagreement.explanation()).into(),
            ..wire::Disagreement::default()
        })
    }

    fn verdict(
        verdict: &DecoderVerdict,
        budget: &mut PassBudget<'_>,
    ) -> Result<wire::DecoderVerdict, PassStop> {
        budget.charge_payload(size_of::<wire::DecoderVerdict>())?;
        let outcome = match verdict {
            DecoderVerdict::Decoded { length, mnemonic } => {
                budget.charge_payload(size_of::<wire::DecodedInstruction>())?;
                budget.charge_payload(mnemonic.as_str().len())?;
                decoder_verdict::Outcome::from(wire::DecodedInstruction {
                    length: u32::from(length.get()),
                    mnemonic: mnemonic.as_str().to_owned(),
                    ..wire::DecodedInstruction::default()
                })
            }
            DecoderVerdict::Failed(error) => {
                budget.charge_payload(size_of::<wire::DecodeFailure>())?;
                decoder_verdict::Outcome::Failure(
                    super::decode_failure_mapping::DecodeFailureMapping::of(*error).into(),
                )
            }
        };
        Ok(wire::DecoderVerdict {
            outcome: Some(outcome),
            ..wire::DecoderVerdict::default()
        })
    }

    fn explanation(class: Option<ExplanationClass>) -> wire::ExplanationClass {
        match class {
            None => wire::ExplanationClass::EXPLANATION_CLASS_UNSPECIFIED,
            Some(ExplanationClass::ConditionCodeSynonym) => {
                wire::ExplanationClass::EXPLANATION_CLASS_CONDITION_CODE_SYNONYM
            }
            Some(ExplanationClass::OperandSizeForm) => {
                wire::ExplanationClass::EXPLANATION_CLASS_OPERAND_SIZE_FORM
            }
            Some(ExplanationClass::InterruptForm) => {
                wire::ExplanationClass::EXPLANATION_CLASS_INTERRUPT_FORM
            }
            Some(ExplanationClass::ReservedHintNop) => {
                wire::ExplanationClass::EXPLANATION_CLASS_RESERVED_HINT_NOP
            }
            Some(ExplanationClass::FarBranchForm) => {
                wire::ExplanationClass::EXPLANATION_CLASS_FAR_BRANCH_FORM
            }
            Some(ExplanationClass::RefusedDefinedEncoding) => {
                wire::ExplanationClass::EXPLANATION_CLASS_REFUSED_DEFINED_ENCODING
            }
            Some(ExplanationClass::AcceptedUndefinedEncoding) => {
                wire::ExplanationClass::EXPLANATION_CLASS_ACCEPTED_UNDEFINED_ENCODING
            }
        }
    }

    /// The number of disagreements of each class of explanation, the unexplained ones as the unspecified class.
    fn counts(
        report: &ComparisonReport,
        budget: &mut PassBudget<'_>,
    ) -> Result<Vec<wire::ExplanationCount>, PassStop> {
        let mut unexplained = 0;
        for disagreement in report.disagreements() {
            budget.checkpoint()?;
            if disagreement.explanation().is_none() {
                unexplained += 1;
            }
        }
        budget.charge_storage::<wire::ExplanationCount>(0)?;
        let mut counts = vec![wire::ExplanationCount {
            explanation: wire::ExplanationClass::EXPLANATION_CLASS_UNSPECIFIED.into(),
            count: unexplained,
            ..wire::ExplanationCount::default()
        }];
        for class in ExplanationClass::ALL {
            let mut count = 0;
            for disagreement in report.disagreements() {
                budget.checkpoint()?;
                if disagreement.explanation() == Some(class) {
                    count += 1;
                }
            }
            if count != 0 {
                budget.charge_storage::<wire::ExplanationCount>(0)?;
                counts.push(wire::ExplanationCount {
                    explanation: Self::explanation(Some(class)).into(),
                    count,
                    ..wire::ExplanationCount::default()
                });
            }
        }
        Ok(counts)
    }
}
