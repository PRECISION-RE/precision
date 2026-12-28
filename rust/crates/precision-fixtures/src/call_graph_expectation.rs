use precision_contract::precision::analysis::v1 as wire;

use crate::SMALL_IMAGE_TEXT_ADDRESS;

/// Asserts the call graph and flow references of the small image's analysis report.
///
/// The first edge is a direct call from the entry to `+16`, resolved to the import slot at `+0x150`.
/// The second edge is an indirect call at `+5` through the slot at `+0x154`.
/// The third edge is the tail call from `+16` to `+24`.
pub fn assert_small_call_graph(report: &wire::AnalyzeStaticResponse) {
    let graph = report.call_graph.as_option().unwrap();
    let entry = SMALL_IMAGE_TEXT_ADDRESS;
    assert_eq!(graph.functions, [entry, entry + 16, entry + 24]);
    assert_eq!(graph.edges.len(), 3);
    for (edge, source, callee) in [
        (&graph.edges[0], entry, Some(entry + 16)),
        (&graph.edges[1], entry + 5, None),
    ] {
        assert_eq!(edge.caller, entry);
        assert_eq!(edge.callee, callee);
        assert_eq!(edge.transfer.source, source);
        let original = report
            .references
            .iter()
            .find(|transfer| transfer.source == source)
            .unwrap();
        assert_eq!(edge.transfer.as_option(), Some(original));
    }
    assert_eq!(graph.edges[0].transfer.target, Some(entry + 16));
    assert_eq!(
        graph.edges[0].transfer.kind.as_known(),
        Some(wire::FlowEdgeKind::FLOW_EDGE_KIND_CALL)
    );
    assert_eq!(
        graph.edges[0].transfer.resolution.jump_addresses,
        [entry + 16, entry + 24]
    );
    assert_eq!(graph.edges[0].transfer.resolution.address, entry + 0x150);
    assert_eq!(graph.edges[1].transfer.pointer_slot, Some(entry + 0x154));
    assert_eq!(
        graph.edges[1].transfer.kind.as_known(),
        Some(wire::FlowEdgeKind::FLOW_EDGE_KIND_INDIRECT_CALL)
    );
    assert_eq!(graph.edges[1].transfer.resolution.address, entry + 0x154);
    let tail = &graph.edges[2];
    assert_eq!(tail.caller, entry + 16);
    assert_eq!(tail.callee, Some(entry + 24));
    let original = report
        .references
        .iter()
        .find(|edge| edge.source == entry + 16)
        .unwrap();
    assert_eq!(
        original.kind.as_known(),
        Some(wire::FlowEdgeKind::FLOW_EDGE_KIND_BRANCH)
    );
    let mut scoped = original.clone();
    scoped.kind = wire::FlowEdgeKind::FLOW_EDGE_KIND_TAIL_CALL.into();
    assert_eq!(tail.transfer.as_option(), Some(&scoped));
}
