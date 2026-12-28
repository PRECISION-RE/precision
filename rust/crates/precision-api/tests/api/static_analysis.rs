//! Recursive analysis through the generated Connect service and validators.

use crate::support::{Harness, code_of, human};
use connectrpc::ErrorCode;
use precision_contract::precision::analysis::v1::{
    AnalysisDiagnosticCode, AnalyzeStaticRequest, AnalyzeStaticResponse, DecodeFailure,
    FlowEdgeKind, LoadInputRequest,
};
use precision_fixtures::SMALL_IMAGE_TEXT_ADDRESS;

#[tokio::test]
async fn candidates_and_producer_identity_arrive_through_the_contract() {
    let harness = Harness::new();
    let who = human("cli", "alice");
    let input = harness.load_small_image(&who).await;
    let response = harness
        .analysis(&who)
        .analyze_static(AnalyzeStaticRequest {
            input: input.clone(),
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned();
    assert_eq!(response.input, input);
    assert_eq!(response.decoder, "iced-x86");
    assert_eq!(response.producer, "recursive-static-analysis");
    assert_eq!(response.producer_version, env!("CARGO_PKG_VERSION"));
    assert_eq!(response.functions.len(), 1);
    assert_eq!(response.functions[0].entry, SMALL_IMAGE_TEXT_ADDRESS);
    assert_eq!(response.functions[0].blocks.len(), 1);
    assert_eq!(
        response.functions[0].blocks[0].end_exclusive,
        SMALL_IMAGE_TEXT_ADDRESS + 5
    );
    assert_eq!(
        response.references[0].kind.as_known(),
        Some(FlowEdgeKind::FLOW_EDGE_KIND_RETURN)
    );
    assert_eq!(response.diagnostics.len(), 0);
}

#[tokio::test]
async fn invalid_string_minimum_is_rejected_before_analysis() {
    let harness = Harness::new();
    let who = human("cli", "alice");
    let input = harness.load_small_image(&who).await;
    let error = harness
        .analysis(&who)
        .analyze_static(AnalyzeStaticRequest {
            input,
            minimum_string_characters: Some(0),
            ..Default::default()
        })
        .await;
    assert_eq!(code_of(error), ErrorCode::InvalidArgument);
}

#[tokio::test]
async fn switch_evidence_and_case_only_discovery_reach_the_shared_contract() {
    let harness = Harness::new();
    let who = human("cli", "alice");
    let path = harness.directory.root().join("switch.exe");
    std::fs::write(&path, precision_fixtures::switch_image()).unwrap();
    let loaded = harness
        .analysis(&who)
        .load_input(LoadInputRequest {
            path: path.to_string_lossy().into_owned(),
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned();
    let response = harness
        .analysis(&who)
        .analyze_static(AnalyzeStaticRequest {
            input: loaded.input,
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned();
    assert_eq!(response.jump_tables.len(), 1);
    let table = &response.jump_tables[0];
    assert_eq!(table.dispatch, SMALL_IMAGE_TEXT_ADDRESS + 5);
    assert_eq!(table.comparison, Some(SMALL_IMAGE_TEXT_ADDRESS));
    assert_eq!(table.guard, Some(SMALL_IMAGE_TEXT_ADDRESS + 3));
    assert_eq!(table.default_target, Some(SMALL_IMAGE_TEXT_ADDRESS + 0x40));
    assert_eq!(table.mask, None);
    assert_eq!(table.index_table, None);
    assert_eq!(table.entries.len(), 3);
    assert_eq!(table.entries[2].index, 2);
    assert_eq!(table.entries[2].slot, SMALL_IMAGE_TEXT_ADDRESS + 0x88);
    assert_eq!(table.entries[0].target, table.entries[2].target);
    assert_eq!(response.functions.len(), 2);
    assert_eq!(
        response
            .references
            .iter()
            .filter(|edge| edge.kind.as_known() == Some(FlowEdgeKind::FLOW_EDGE_KIND_SWITCH_CASE))
            .count(),
        2
    );
}

#[tokio::test]
async fn decoder_refusal_retains_its_exact_cause_on_the_wire() {
    let harness = Harness::new();
    let who = human("cli", "alice");
    let mut bytes = precision_fixtures::small_image();
    bytes[0x200..0x202].copy_from_slice(&[0xf0, 0x90]);
    let path = harness.directory.root().join("invalid.exe");
    std::fs::write(&path, bytes).unwrap();
    let loaded = harness
        .analysis(&who)
        .load_input(LoadInputRequest {
            path: path.to_string_lossy().into_owned(),
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned();
    let response = harness
        .analysis(&who)
        .analyze_static(AnalyzeStaticRequest {
            input: loaded.input,
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned();
    assert_eq!(response.diagnostics.len(), 1);
    assert_eq!(
        response.diagnostics[0].code.as_known(),
        Some(AnalysisDiagnosticCode::ANALYSIS_DIAGNOSTIC_CODE_DECODE)
    );
    assert_eq!(
        response.diagnostics[0]
            .decode_failure
            .as_ref()
            .and_then(buffa::EnumValue::as_known),
        Some(DecodeFailure::DECODE_FAILURE_INVALID)
    );
}

#[tokio::test]
async fn thunk_paths_and_import_slots_arrive_without_changing_encoded_targets() {
    use precision_contract::precision::analysis::v1::TransferDestinationKind;
    let harness = Harness::new();
    let who = human("cli", "alice");
    let path = harness.directory.root().join("import-thunks.exe");
    std::fs::write(&path, precision_fixtures::import_thunk_image()).unwrap();
    let loaded = harness
        .analysis(&who)
        .load_input(LoadInputRequest {
            path: path.to_string_lossy().into_owned(),
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned();
    let response = harness
        .analysis(&who)
        .analyze_static(AnalyzeStaticRequest {
            input: loaded.input,
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned();
    let call = response
        .references
        .iter()
        .find(|edge| edge.source == SMALL_IMAGE_TEXT_ADDRESS)
        .unwrap();
    assert_eq!(call.target, Some(SMALL_IMAGE_TEXT_ADDRESS + 16));
    let resolved = call.resolution.as_option().unwrap();
    assert_eq!(
        resolved.jump_addresses,
        [SMALL_IMAGE_TEXT_ADDRESS + 16, SMALL_IMAGE_TEXT_ADDRESS + 24]
    );
    assert_eq!(
        resolved.kind.as_known(),
        Some(TransferDestinationKind::TRANSFER_DESTINATION_KIND_IMPORT_SLOT)
    );
    assert_eq!(resolved.address, SMALL_IMAGE_TEXT_ADDRESS + 0x150);
    assert_eq!(response.functions[1].thunk.as_option(), Some(resolved));
}

#[tokio::test]
async fn rtti_classes_and_virtual_only_methods_reach_the_contract() {
    use precision_contract::precision::analysis::v1::__buffa::oneof::static_msvc_diagnostic::Cause;
    use precision_contract::precision::analysis::v1::StaticSeedOrigin;
    let harness = Harness::new();
    let who = human("cli", "alice");
    let path = harness.directory.root().join("rtti.exe");
    let mut bytes = precision_fixtures::msvc_rtti_image();
    bytes[0x420..0x424].copy_from_slice(&1_u32.to_le_bytes());
    std::fs::write(&path, bytes).unwrap();
    let loaded = harness
        .analysis(&who)
        .load_input(LoadInputRequest {
            path: path.to_string_lossy().into_owned(),
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned();
    let response = harness
        .analysis(&who)
        .analyze_static(AnalyzeStaticRequest {
            input: loaded.input,
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned();
    assert_eq!(response.functions.len(), 3);
    assert_eq!(response.classes.len(), 1);
    let class = &response.classes[0];
    assert_eq!(class.decorated_name, ".?AVDerived@@");
    assert_eq!(class.type_descriptor, 0x0040_2080);
    assert_eq!(class.bases.len(), 3);
    assert_eq!(class.bases[2].displacement.vbtable_pointer_offset, 8);
    assert_eq!(response.virtual_tables.len(), 1);
    let table = &response.virtual_tables[0];
    assert_eq!(table.methods.len(), 3);
    assert_eq!(table.methods[0].target, table.methods[2].target);
    assert_eq!(response.metadata_diagnostics.len(), 1);
    assert!(matches!(
        response.metadata_diagnostics[0].cause,
        Some(Cause::LocatorSignature(1))
    ));
    assert_eq!(response.metadata_diagnostics[0].address, 0x0040_2020);
    assert!(
        response.functions[1]
            .evidence
            .iter()
            .all(|evidence| evidence.origin.as_known()
                == Some(StaticSeedOrigin::STATIC_SEED_ORIGIN_VIRTUAL_TABLE))
    );
}

/// Entry of every function of the report.
fn entries(response: &AnalyzeStaticResponse) -> Vec<u64> {
    response
        .functions
        .iter()
        .map(|function| function.entry)
        .collect()
}

#[tokio::test]
async fn no_rtti_tables_retain_uncertain_object_store_evidence_on_the_wire() {
    use precision_contract::precision::analysis::v1::{
        StaticVirtualPointerWriteOrigin, StaticX86Register32,
    };
    use precision_contract::precision::analysis::v1::__buffa::oneof::static_virtual_table_boundary::Kind;
    let harness = Harness::new();
    let who = human("cli", "alice");
    let path = harness.directory.root().join("object-tables.exe");
    std::fs::write(&path, precision_fixtures::msvc_object_tables_image()).unwrap();
    let loaded = harness
        .analysis(&who)
        .load_input(LoadInputRequest {
            path: path.to_string_lossy().into_owned(),
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned();
    let response = harness
        .analysis(&who)
        .analyze_static(AnalyzeStaticRequest {
            input: loaded.input,
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned();
    // The entry, three methods and the store at 0x00401050, which stands between filler as a function does.
    // The store at 0x00401060 takes its object in esi, so it is a block of some function.
    assert_eq!(
        entries(&response),
        [
            0x0040_1000,
            0x0040_1020,
            0x0040_1030,
            0x0040_1040,
            0x0040_1050
        ]
    );
    assert_eq!(response.classes.len(), 0);
    assert_eq!(response.virtual_tables.len(), 2);
    let first = &response.virtual_tables[0];
    assert!(first.rtti.as_option().is_none());
    assert_eq!(first.methods.len(), 3);
    assert_eq!(first.boundary.kind, Some(Kind::FollowingTable(true)));
    assert_eq!(first.boundary.slot, 0x0040_220c);
    assert_eq!(first.object_writes[0].instruction, 0x0040_1050);
    assert_eq!(
        first.object_writes[0].origin.as_known(),
        Some(StaticVirtualPointerWriteOrigin::STATIC_VIRTUAL_POINTER_WRITE_ORIGIN_CONTROL_FLOW)
    );
    assert_eq!(
        first.object_writes[0].base.as_known(),
        Some(StaticX86Register32::STATIC_X86_REGISTER32_ECX)
    );
    let second = &response.virtual_tables[1];
    assert_eq!(second.object_writes[0].displacement, 8);
    assert_eq!(
        second.object_writes[0].origin.as_known(),
        Some(StaticVirtualPointerWriteOrigin::STATIC_VIRTUAL_POINTER_WRITE_ORIGIN_BYTE_SCAN)
    );
    assert_eq!(
        second.object_writes[0].base.as_known(),
        Some(StaticX86Register32::STATIC_X86_REGISTER32_ESI)
    );
}
#[tokio::test]
async fn compiler_exception_metadata_and_funclet_evidence_reach_the_contract() {
    use precision_contract::precision::analysis::v1::{StaticExceptionVersion, StaticSeedOrigin};
    let harness = Harness::new();
    let who = human("cli", "alice");
    let path = harness.directory.root().join("exceptions.exe");
    std::fs::write(&path, precision_fixtures::msvc_exceptions_image()).unwrap();
    let loaded = harness
        .analysis(&who)
        .load_input(LoadInputRequest {
            path: path.to_string_lossy().into_owned(),
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned();
    let response = harness
        .analysis(&who)
        .analyze_static(AnalyzeStaticRequest {
            input: loaded.input,
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned();
    // The entry, two cleanups, two catches and the stub that hands the descriptor to the handler.
    assert_eq!(
        entries(&response),
        [
            0x0040_1000,
            0x0040_1020,
            0x0040_1030,
            0x0040_1040,
            0x0040_1050,
            0x0040_1060
        ]
    );
    assert_eq!(response.exception_functions.len(), 1);
    let metadata = &response.exception_functions[0];
    assert_eq!(metadata.descriptor, 0x0040_2000);
    assert_eq!(
        metadata.version.as_known(),
        Some(StaticExceptionVersion::STATIC_EXCEPTION_VERSION_VC8)
    );
    assert_eq!(metadata.bbt_flags, 5);
    assert_eq!(metadata.unwind[0].to_state, -1);
    assert_eq!(metadata.unwind[1].action, None);
    assert_eq!(metadata.tries[0].catches[0].object_displacement, -12);
    assert_eq!(
        metadata.tries[0].catches[0].decorated_name.as_deref(),
        Some(".H")
    );
    assert_eq!(metadata.tries[0].catches[1].type_descriptor, None);
    assert_eq!(metadata.specification.types[0].handler, None);
    assert_eq!(metadata.registrations[0].instruction, 0x0040_1060);
    assert!(
        response.functions[1]
            .evidence
            .iter()
            .all(|evidence| evidence.origin.as_known()
                == Some(StaticSeedOrigin::STATIC_SEED_ORIGIN_CXX_EXCEPTION))
    );
}
