use super::StaticMapping;
use precision_binary_model::VirtualAddress;
use precision_fixtures::survives;
use precision_static_analysis::{
    CallGraph, CallGraphEdge, ControlFlowEdge, EdgeKind, StaticAnalysis, TransferDestination,
    TransferResolution,
};
use protovalidate_buffa::Validate;
use serde_json::json;

#[test]
fn original_call_topology_preserves_zero_presence_full_width_and_import_resolution() {
    let graph = CallGraph::builder()
        .functions(vec![VirtualAddress::new(0), VirtualAddress::new(u64::MAX)])
        .edges(vec![
            CallGraphEdge::builder()
                .caller(VirtualAddress::new(u64::MAX))
                .callee(VirtualAddress::new(0))
                .transfer(
                    ControlFlowEdge::builder()
                        .source(VirtualAddress::new(0))
                        .target(VirtualAddress::new(0))
                        .pointer_slot(VirtualAddress::new(u64::MAX))
                        .kind(EdgeKind::TailCall)
                        .resolution(
                            TransferResolution::builder()
                                .path(vec![VirtualAddress::new(0), VirtualAddress::new(u64::MAX)])
                                .destination(TransferDestination::ImportSlot(VirtualAddress::new(
                                    u64::MAX,
                                )))
                                .build(),
                        )
                        .build(),
                )
                .build(),
        ])
        .build();
    let projected = StaticMapping::call_graph(&graph);
    projected.validate().unwrap();
    survives(&projected);
    assert_eq!(
        serde_json::to_value(projected).unwrap(),
        json!({
            "functions":["0","18446744073709551615"],
            "edges":[{"caller":"18446744073709551615","callee":"0","transfer":{
                "target":"0","pointerSlot":"18446744073709551615","kind":"FLOW_EDGE_KIND_TAIL_CALL",
                "resolution":{"jumpAddresses":["0","18446744073709551615"],"kind":"TRANSFER_DESTINATION_KIND_IMPORT_SLOT","address":"18446744073709551615"}
            }}]
        })
    );
}

#[test]
fn original_report_graph_absence_is_distinct_from_an_explicit_empty_graph() {
    let mut report = StaticAnalysis::builder()
        .functions(Vec::new())
        .references(Vec::new())
        .diagnostics(Vec::new())
        .build();
    let absent = StaticMapping::analysis_borrowed(&report, "input", "decoder");
    assert!(!absent.call_graph.is_set());
    survives(&absent);
    report.call_graph = Some(
        CallGraph::builder()
            .functions(Vec::new())
            .edges(Vec::new())
            .build(),
    );
    let present = StaticMapping::analysis_borrowed(&report, "input", "decoder");
    assert!(present.call_graph.is_set());
    survives(&present);
    assert_eq!(
        serde_json::to_value(&present).unwrap()["callGraph"],
        json!({})
    );
}
