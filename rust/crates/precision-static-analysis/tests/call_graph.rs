//! Actual recursive call topology preserves thunk, import and caller-scoped transfer evidence.

mod support;

use precision_binary_model::VirtualAddress;
use precision_decoder::Decoder;
use precision_decoder_iced_x86::IcedDecoder;
use precision_decoder_yaxpeax_x86::YaxpeaxDecoder;
use precision_fixtures::{SMALL_IMAGE_TEXT_ADDRESS, import_thunk_image};
use precision_loader::Loader;
use precision_loader_object::ObjectLoader;
use precision_pass_host::{Pass, PassBudget, PassIdentity};
use precision_resource_bounds::ResourceBounds;
use precision_static_analysis::{
    AnalysisDiagnosticKind, CallGraphEdge, EdgeKind, RecursiveAnalysis, StaticAnalysis,
    TransferDestination,
};

fn address(offset: u64) -> VirtualAddress {
    VirtualAddress::new(SMALL_IMAGE_TEXT_ADDRESS + offset)
}

fn analyze(
    bytes: &[u8],
    entries: &[VirtualAddress],
    decoder: &dyn Decoder,
) -> Result<StaticAnalysis, Box<dyn std::error::Error>> {
    let bounds = ResourceBounds::default();
    let image = ObjectLoader.load(bytes, &bounds)?;
    let pass = RecursiveAnalysis::builder()
        .identity(PassIdentity::built_in("call-graph-fixture")?)
        .decoder(decoder)
        .image(&image)
        .bytes(bytes)
        .additional_entries(entries)
        .build();
    let context = precision_fixtures::checked_pass_context(&bounds, pass.resource_declarations());
    Ok(pass.run_with_budget(&mut PassBudget::new(&context))?)
}

fn assert_import_stub_tail(report: &StaticAnalysis, edge: &CallGraphEdge) -> Option<()> {
    assert_eq!(edge.caller, address(16));
    assert_eq!(edge.callee, Some(address(24)));
    let original = report
        .references
        .iter()
        .find(|transfer| transfer.source == address(16))?;
    assert_eq!(original.kind, EdgeKind::Branch);
    let mut scoped = original.clone();
    scoped.kind = EdgeKind::TailCall;
    assert_eq!(edge.transfer, scoped);
    Some(())
}

#[test]
fn typed_decoder_keeps_encoded_thunk_callees_and_unresolved_import_endpoints() {
    let report = analyze(&import_thunk_image(), &[], &IcedDecoder).unwrap();
    let graph = report.call_graph.as_ref().unwrap();
    assert_eq!(graph.functions, [address(0), address(16), address(24)]);
    assert_eq!(graph.edges.len(), 3);
    let named = &graph.edges[0];
    assert_eq!(named.caller, address(0));
    assert_eq!(named.callee, Some(address(16)));
    assert_eq!(named.transfer.source, address(0));
    assert_eq!(named.transfer.kind, EdgeKind::Call);
    assert_eq!(named.transfer.target, Some(address(16)));
    let resolution = named.transfer.resolution.as_ref().unwrap();
    assert_eq!(resolution.path, [address(16), address(24)]);
    assert_eq!(
        resolution.destination,
        TransferDestination::ImportSlot(address(0x150))
    );
    let ordinal = &graph.edges[1];
    assert_eq!(ordinal.caller, address(0));
    assert_eq!(ordinal.callee, None);
    assert_eq!(ordinal.transfer.source, address(5));
    assert_eq!(ordinal.transfer.kind, EdgeKind::IndirectCall);
    assert_eq!(ordinal.transfer.target, None);
    assert_eq!(ordinal.transfer.pointer_slot, Some(address(0x154)));
    assert_eq!(
        ordinal.transfer.resolution.as_ref().unwrap().destination,
        TransferDestination::ImportSlot(address(0x154))
    );
    assert_import_stub_tail(&report, &graph.edges[2]).unwrap();
    support::assert_native_report_round_trip(&report).unwrap();
}

#[test]
fn actual_terminal_call_uses_candidate_ownership_without_relabeling_global_branches() {
    let mut bytes = import_thunk_image();
    bytes[0x200] = 0xe9;
    let report = analyze(&bytes, &[address(16)], &IcedDecoder).unwrap();
    let graph = report.call_graph.as_ref().unwrap();
    assert_eq!(graph.functions, [address(0), address(16), address(24)]);
    assert_eq!(graph.edges.len(), 2);
    assert_eq!(graph.edges[0].caller, address(0));
    assert_eq!(graph.edges[0].callee, Some(address(16)));
    assert_eq!(graph.edges[0].transfer.kind, EdgeKind::TailCall);
    assert_eq!(
        graph.edges[0]
            .transfer
            .resolution
            .as_ref()
            .unwrap()
            .destination,
        TransferDestination::ImportSlot(address(0x150))
    );
    assert!(
        report
            .references
            .iter()
            .any(|edge| edge.source == address(0) && edge.kind == EdgeKind::Branch)
    );
    assert_import_stub_tail(&report, &graph.edges[1]).unwrap();
    support::assert_native_report_round_trip(&report).unwrap();
}

#[test]
fn presentation_only_decoder_keeps_missing_semantics_without_invented_calls() {
    let report = analyze(&import_thunk_image(), &[], &YaxpeaxDecoder).unwrap();
    let graph = report.call_graph.as_ref().unwrap();
    assert_eq!(graph.functions, [address(0)]);
    assert_eq!(graph.edges, Vec::<CallGraphEdge>::new());
    assert!(
        report
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.address == address(0)
                && matches!(diagnostic.kind, AnalysisDiagnosticKind::MissingSemantics))
    );
    support::assert_native_report_round_trip(&report).unwrap();
}
