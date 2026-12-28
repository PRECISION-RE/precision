use precision_contract::precision::analysis::v1 as wire;
use precision_static_analysis::{
    ANALYZER_VERSION, AnalysisDiagnosticKind, EdgeKind, IndexBound, RECURSIVE_ANALYSIS_PASS_NAME,
    SeedOrigin, StaticAnalysis, TransferDestination, TransferResolution,
};

#[cfg(test)]
mod call_graph_tests;
#[cfg(test)]
mod seed_evidence_tests;

/// Wire projection of recursive-analysis candidates and unresolved evidence.
#[derive(Debug)]
pub(crate) struct StaticMapping;

impl StaticMapping {
    /// Projects candidates without promoting them to accepted project facts.
    pub(crate) fn analysis(
        analysis: StaticAnalysis,
        input: &str,
        decoder: &str,
    ) -> wire::AnalyzeStaticResponse {
        let projected = Self::analysis_borrowed(&analysis, input, decoder);
        drop(analysis);
        projected
    }

    /// Projects an original borrowed report during pre-publication admission.
    pub(crate) fn analysis_borrowed(
        analysis: &StaticAnalysis,
        input: &str,
        decoder: &str,
    ) -> wire::AnalyzeStaticResponse {
        wire::AnalyzeStaticResponse {
            call_graph: analysis.call_graph.as_ref().map(Self::call_graph).into(),
            functions: analysis.functions.iter().map(Self::function).collect(),
            references: analysis.references.iter().map(Self::edge).collect(),
            data_references: analysis
                .data_references
                .iter()
                .map(Self::data_reference)
                .collect(),
            strings: analysis
                .strings
                .iter()
                .map(|candidate| wire::StaticStringCandidate {
                    address: candidate.address.get(),
                    encoding: match candidate.encoding {
                        precision_static_analysis::StringEncoding::Ascii => {
                            wire::StaticStringEncoding::STATIC_STRING_ENCODING_ASCII
                        }
                        precision_static_analysis::StringEncoding::Utf16Le => {
                            wire::StaticStringEncoding::STATIC_STRING_ENCODING_UTF16_LE
                        }
                    }
                    .into(),
                    text: candidate.text.clone(),
                    references: candidate
                        .references
                        .iter()
                        .map(Self::data_reference)
                        .collect(),
                    ..Default::default()
                })
                .collect(),
            diagnostics: analysis
                .diagnostics
                .iter()
                .map(|diagnostic| wire::StaticAnalysisDiagnostic {
                    address: diagnostic.address.get(),
                    code: Self::diagnostic(&diagnostic.kind).into(),
                    decode_failure: match &diagnostic.kind {
                        AnalysisDiagnosticKind::Decode(error) => Some(
                            super::decode_failure_mapping::DecodeFailureMapping::of(*error).into(),
                        ),
                        _ => None,
                    },
                    ..Default::default()
                })
                .collect(),
            producer: RECURSIVE_ANALYSIS_PASS_NAME.to_owned(),
            producer_version: ANALYZER_VERSION.to_owned(),
            input: input.to_owned(),
            decoder: decoder.to_owned(),
            classes: analysis
                .classes
                .iter()
                .map(super::cpp_mapping::CppMapping::class)
                .collect(),
            virtual_tables: analysis
                .virtual_tables
                .iter()
                .map(super::cpp_mapping::CppMapping::table)
                .collect(),
            exception_functions: analysis
                .exception_functions
                .iter()
                .map(super::exception_mapping::ExceptionMapping::function)
                .collect(),
            metadata_diagnostics: analysis
                .metadata_diagnostics
                .iter()
                .map(super::cpp_mapping::CppMapping::diagnostic)
                .collect(),
            jump_tables: analysis.jump_tables.iter().map(Self::jump_table).collect(),
            seh_functions: analysis
                .seh_functions
                .iter()
                .map(super::seh_mapping::SehMapping::function)
                .collect(),
            seh_registrations: analysis
                .seh_registrations
                .iter()
                .copied()
                .map(super::seh_mapping::SehMapping::registration)
                .collect(),
            seh_diagnostics: analysis
                .seh_diagnostics
                .iter()
                .map(super::seh_mapping::SehMapping::diagnostic)
                .collect(),
            refused_string_count: analysis.refused_string_count,
            ..Default::default()
        }
    }

    /// The producer identity and the sizes of a report, with none of its lists.
    pub(crate) fn summary(
        analysis: &StaticAnalysis,
        input: &str,
        decoder: &str,
        cache: wire::NativeReportCacheOutcome,
    ) -> wire::AnalyzeStaticResponse {
        let size = |rows: usize| rows as u64;
        wire::AnalyzeStaticResponse {
            producer: RECURSIVE_ANALYSIS_PASS_NAME.to_owned(),
            producer_version: ANALYZER_VERSION.to_owned(),
            input: input.to_owned(),
            decoder: decoder.to_owned(),
            summary: wire::StaticAnalysisSummary {
                function_count: size(analysis.functions.len()),
                reference_count: size(analysis.references.len()),
                data_reference_count: size(analysis.data_references.len()),
                string_count: size(analysis.strings.len()),
                jump_table_count: size(analysis.jump_tables.len()),
                class_count: size(analysis.classes.len()),
                virtual_table_count: size(analysis.virtual_tables.len()),
                exception_function_count: size(analysis.exception_functions.len()),
                diagnostic_count: size(analysis.diagnostics.len()),
                refused_string_count: analysis.refused_string_count,
                cache: cache.into(),
                ..Default::default()
            }
            .into(),
            ..Default::default()
        }
    }

    fn call_graph(graph: &precision_static_analysis::CallGraph) -> wire::StaticCallGraph {
        wire::StaticCallGraph {
            functions: graph.functions.iter().map(|entry| entry.get()).collect(),
            edges: graph
                .edges
                .iter()
                .map(|edge| wire::StaticCallGraphEdge {
                    caller: edge.caller.get(),
                    callee: edge.callee.map(precision_binary_model::VirtualAddress::get),
                    transfer: Self::edge(&edge.transfer).into(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    fn function(
        function: &precision_static_analysis::FunctionCandidate,
    ) -> wire::StaticFunctionCandidate {
        wire::StaticFunctionCandidate {
            entry: function.entry.get(),
            thunk: function.thunk.as_ref().map(Self::resolution).into(),
            evidence: function
                .evidence
                .iter()
                .map(|evidence| wire::StaticSeedEvidence {
                    origin: Self::origin(evidence.origin).into(),
                    source: evidence
                        .source
                        .map(precision_binary_model::VirtualAddress::get),
                    ..Default::default()
                })
                .collect(),
            blocks: function
                .blocks
                .iter()
                .map(|block| wire::StaticBasicBlock {
                    start: block.start.get(),
                    end_exclusive: block.end_exclusive.get(),
                    successors: block.successors.iter().map(Self::edge).collect(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    fn jump_table(table: &precision_static_analysis::JumpTable) -> wire::StaticJumpTable {
        let mut bounded = wire::StaticJumpTable {
            dispatch: table.dispatch.get(),
            index_register: super::x86_mapping::X86Mapping::register(table.index_register).into(),
            entries: table
                .entries
                .iter()
                .map(|entry| wire::StaticJumpTableEntry {
                    index: entry.index,
                    slot: entry.slot.get(),
                    target: entry.target.get(),
                    ..Default::default()
                })
                .collect(),
            index_table: table
                .index_table
                .map(precision_binary_model::VirtualAddress::get),
            ..Default::default()
        };
        match table.bound {
            IndexBound::Guard {
                comparison,
                guard,
                default_target,
            } => {
                bounded.comparison = Some(comparison.get());
                bounded.guard = Some(guard.get());
                bounded.default_target = Some(default_target.get());
            }
            IndexBound::Mask { instruction } => bounded.mask = Some(instruction.get()),
        }
        bounded
    }

    fn edge(edge: &precision_static_analysis::ControlFlowEdge) -> wire::FlowEdge {
        wire::FlowEdge {
            source: edge.source.get(),
            target: edge.target.map(precision_binary_model::VirtualAddress::get),
            pointer_slot: edge
                .pointer_slot
                .map(precision_binary_model::VirtualAddress::get),
            kind: Self::kind(edge.kind).into(),
            resolution: edge.resolution.as_ref().map(Self::resolution).into(),
            ..Default::default()
        }
    }

    pub(crate) fn resolution(resolution: &TransferResolution) -> wire::TransferResolution {
        use wire::TransferDestinationKind as W;
        let (kind, address) = match resolution.destination {
            TransferDestination::Code(address) => (W::TRANSFER_DESTINATION_KIND_CODE, address),
            TransferDestination::ImportSlot(address) => {
                (W::TRANSFER_DESTINATION_KIND_IMPORT_SLOT, address)
            }
            TransferDestination::Indirect(address) => {
                (W::TRANSFER_DESTINATION_KIND_INDIRECT, address)
            }
            TransferDestination::Undecoded(address) => {
                (W::TRANSFER_DESTINATION_KIND_UNDECODED, address)
            }
            TransferDestination::UnknownSemantics(address) => {
                (W::TRANSFER_DESTINATION_KIND_UNKNOWN_SEMANTICS, address)
            }
            TransferDestination::Cycle(address) => (W::TRANSFER_DESTINATION_KIND_CYCLE, address),
        };
        wire::TransferResolution {
            jump_addresses: resolution
                .path
                .iter()
                .map(|address| address.get())
                .collect(),
            kind: kind.into(),
            address: address.get(),
            ..Default::default()
        }
    }

    fn data_reference(
        reference: &precision_static_analysis::DataReference,
    ) -> wire::StaticDataReference {
        wire::StaticDataReference {
            source: reference.source.get(),
            target: reference.target.get(),
            evidence: match reference.kind {
                precision_decoder::AddressOperandKind::Memory => {
                    wire::StaticAddressEvidence::STATIC_ADDRESS_EVIDENCE_MEMORY
                }
                precision_decoder::AddressOperandKind::Immediate => {
                    wire::StaticAddressEvidence::STATIC_ADDRESS_EVIDENCE_IMMEDIATE_CANDIDATE
                }
            }
            .into(),
            ..Default::default()
        }
    }

    pub(crate) const fn origin(origin: SeedOrigin) -> wire::StaticSeedOrigin {
        use wire::StaticSeedOrigin as W;
        match origin {
            SeedOrigin::EntryPoint => W::STATIC_SEED_ORIGIN_ENTRY_POINT,
            SeedOrigin::Export => W::STATIC_SEED_ORIGIN_EXPORT,
            SeedOrigin::TlsCallback => W::STATIC_SEED_ORIGIN_TLS_CALLBACK,
            SeedOrigin::SafeSeh => W::STATIC_SEED_ORIGIN_SAFE_SEH,
            SeedOrigin::User => W::STATIC_SEED_ORIGIN_USER,
            SeedOrigin::DirectCall => W::STATIC_SEED_ORIGIN_DIRECT_CALL,
            SeedOrigin::VirtualTable => W::STATIC_SEED_ORIGIN_VIRTUAL_TABLE,
            SeedOrigin::CxxException => W::STATIC_SEED_ORIGIN_CXX_EXCEPTION,
            SeedOrigin::ProloguePattern => W::STATIC_SEED_ORIGIN_PROLOGUE_PATTERN,
            SeedOrigin::ImportThunk => W::STATIC_SEED_ORIGIN_IMPORT_THUNK,
            SeedOrigin::InitializerTable => W::STATIC_SEED_ORIGIN_INITIALIZER_TABLE,
            SeedOrigin::SehRegistration => W::STATIC_SEED_ORIGIN_SEH_REGISTRATION,
            SeedOrigin::SehScope => W::STATIC_SEED_ORIGIN_SEH_SCOPE,
            SeedOrigin::SehHelper => W::STATIC_SEED_ORIGIN_SEH_HELPER,
            SeedOrigin::StoredAddress => W::STATIC_SEED_ORIGIN_STORED_ADDRESS,
            SeedOrigin::OperandAddress => W::STATIC_SEED_ORIGIN_OPERAND_ADDRESS,
            SeedOrigin::UnreachedCode => W::STATIC_SEED_ORIGIN_UNREACHED_CODE,
            SeedOrigin::JumpTarget => W::STATIC_SEED_ORIGIN_JUMP_TARGET,
        }
    }

    const fn kind(kind: EdgeKind) -> wire::FlowEdgeKind {
        use wire::FlowEdgeKind as W;
        match kind {
            EdgeKind::Fallthrough => W::FLOW_EDGE_KIND_FALLTHROUGH,
            EdgeKind::Branch => W::FLOW_EDGE_KIND_BRANCH,
            EdgeKind::Call => W::FLOW_EDGE_KIND_CALL,
            EdgeKind::TailCall => W::FLOW_EDGE_KIND_TAIL_CALL,
            EdgeKind::IndirectCall => W::FLOW_EDGE_KIND_INDIRECT_CALL,
            EdgeKind::IndirectJump => W::FLOW_EDGE_KIND_INDIRECT_JUMP,
            EdgeKind::Return => W::FLOW_EDGE_KIND_RETURN,
            EdgeKind::Interrupt => W::FLOW_EDGE_KIND_INTERRUPT,
            EdgeKind::Exception => W::FLOW_EDGE_KIND_EXCEPTION,
            EdgeKind::FarTransfer => W::FLOW_EDGE_KIND_FAR_TRANSFER,
            EdgeKind::Unknown => W::FLOW_EDGE_KIND_UNKNOWN,
            EdgeKind::SwitchCase => W::FLOW_EDGE_KIND_SWITCH_CASE,
        }
    }

    const fn diagnostic(kind: &AnalysisDiagnosticKind) -> wire::AnalysisDiagnosticCode {
        use wire::AnalysisDiagnosticCode as W;
        match kind {
            AnalysisDiagnosticKind::Unmapped => W::ANALYSIS_DIAGNOSTIC_CODE_UNMAPPED,
            AnalysisDiagnosticKind::NonExecutable => W::ANALYSIS_DIAGNOSTIC_CODE_NON_EXECUTABLE,
            AnalysisDiagnosticKind::Decode(_) => W::ANALYSIS_DIAGNOSTIC_CODE_DECODE,
            AnalysisDiagnosticKind::MissingSemantics => {
                W::ANALYSIS_DIAGNOSTIC_CODE_MISSING_SEMANTICS
            }
            AnalysisDiagnosticKind::InvalidLength => W::ANALYSIS_DIAGNOSTIC_CODE_INVALID_LENGTH,
            AnalysisDiagnosticKind::AddressOverflow => W::ANALYSIS_DIAGNOSTIC_CODE_ADDRESS_OVERFLOW,
            AnalysisDiagnosticKind::Overlap => W::ANALYSIS_DIAGNOSTIC_CODE_OVERLAP,
            AnalysisDiagnosticKind::RoutineSearchStopped => {
                W::ANALYSIS_DIAGNOSTIC_CODE_ROUTINE_SEARCH_STOPPED
            }
        }
    }
}
