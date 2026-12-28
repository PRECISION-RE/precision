use super::build;
use crate::{
    BasicBlock, ControlFlowEdge, EdgeKind, FunctionCandidate, TransferDestination,
    TransferResolution,
};
use precision_binary_model::VirtualAddress;
use precision_pass_host::{PassBudget, PassContext, PassStop};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

fn context(bounds: ResourceBounds) -> PassContext {
    precision_fixtures::checked_pass_context(&bounds, PassBudget::resource_declarations())
}

fn function(entry: u64, transfers: Vec<ControlFlowEdge>) -> FunctionCandidate {
    FunctionCandidate::builder()
        .entry(VirtualAddress::new(entry))
        .evidence(Vec::new())
        .blocks(
            transfers
                .into_iter()
                .map(|transfer| {
                    BasicBlock::builder()
                        .start(transfer.source)
                        .end_exclusive(VirtualAddress::new(
                            transfer.source.get().checked_add(1).unwrap(),
                        ))
                        .successors(vec![transfer])
                        .build()
                })
                .collect(),
        )
        .build()
}

#[test]
fn shared_callers_isolated_nodes_and_terminal_calls_keep_original_ownership() {
    let direct = ControlFlowEdge::builder()
        .source(VirtualAddress::new(11))
        .target(VirtualAddress::new(30))
        .kind(EdgeKind::Call)
        .build();
    let indirect = ControlFlowEdge::builder()
        .source(VirtualAddress::new(12))
        .pointer_slot(VirtualAddress::new(40))
        .kind(EdgeKind::IndirectCall)
        .resolution(
            TransferResolution::builder()
                .path(vec![VirtualAddress::new(50)])
                .destination(TransferDestination::ImportSlot(VirtualAddress::new(60)))
                .build(),
        )
        .build();
    let terminal = ControlFlowEdge::builder()
        .source(VirtualAddress::new(21))
        .target(VirtualAddress::new(10))
        .kind(EdgeKind::TailCall)
        .build();
    let ordinary = ControlFlowEdge::builder()
        .source(VirtualAddress::new(22))
        .target(VirtualAddress::new(30))
        .kind(EdgeKind::Branch)
        .build();
    let functions = [
        function(30, Vec::new()),
        function(
            20,
            vec![direct.clone(), indirect.clone(), terminal.clone(), ordinary],
        ),
        function(10, vec![direct.clone(), indirect.clone()]),
    ];
    let context = context(ResourceBounds::default());
    let graph = build(&functions, &mut PassBudget::new(&context)).unwrap();
    assert_eq!(graph.functions, [10, 20, 30].map(VirtualAddress::new));
    assert_eq!(graph.edges.len(), 5);
    for (edge, (caller, callee, transfer)) in graph.edges.iter().zip([
        (10, Some(30), &direct),
        (10, None, &indirect),
        (20, Some(30), &direct),
        (20, None, &indirect),
        (20, Some(10), &terminal),
    ]) {
        assert_eq!(edge.caller, VirtualAddress::new(caller));
        assert_eq!(edge.callee, callee.map(VirtualAddress::new));
        assert_eq!(&edge.transfer, transfer);
    }
    assert_eq!(
        serde_json::from_slice::<crate::CallGraph>(&serde_json::to_vec(&graph).unwrap()).unwrap(),
        graph
    );
}

#[test]
fn encoded_callees_self_recursion_and_unknown_targets_are_not_rewritten_by_resolution() {
    let thunk = ControlFlowEdge::builder()
        .source(VirtualAddress::new(11))
        .target(VirtualAddress::new(20))
        .kind(EdgeKind::Call)
        .resolution(
            TransferResolution::builder()
                .path(vec![VirtualAddress::new(20)])
                .destination(TransferDestination::Code(VirtualAddress::new(30)))
                .build(),
        )
        .build();
    let recursive = ControlFlowEdge::builder()
        .source(VirtualAddress::new(12))
        .target(VirtualAddress::new(10))
        .kind(EdgeKind::Call)
        .build();
    let external = ControlFlowEdge::builder()
        .source(VirtualAddress::new(13))
        .target(VirtualAddress::new(40))
        .kind(EdgeKind::Call)
        .build();
    let functions = [
        function(10, vec![thunk.clone(), recursive, external.clone()]),
        function(20, Vec::new()),
        function(30, Vec::new()),
    ];
    let context = context(ResourceBounds::default());
    let graph = build(&functions, &mut PassBudget::new(&context)).unwrap();
    assert_eq!(graph.edges[0].callee, Some(VirtualAddress::new(20)));
    assert_eq!(graph.edges[0].transfer, thunk);
    assert_eq!(graph.edges[1].callee, Some(VirtualAddress::new(10)));
    assert_eq!(graph.edges[2].callee, None);
    assert_eq!(graph.edges[2].transfer, external);
    assert_eq!(graph.functions, [10, 20, 30].map(VirtualAddress::new));
}

#[test]
fn zero_and_full_width_entries_remain_distinct_from_unresolved_calls() {
    let call = ControlFlowEdge::builder()
        .source(VirtualAddress::new(0))
        .target(VirtualAddress::new(u64::MAX))
        .kind(EdgeKind::Call)
        .build();
    let unresolved = ControlFlowEdge::builder()
        .source(VirtualAddress::new(1))
        .kind(EdgeKind::IndirectCall)
        .build();
    let zero = ControlFlowEdge::builder()
        .source(VirtualAddress::new(2))
        .target(VirtualAddress::new(0))
        .kind(EdgeKind::Call)
        .build();
    let functions = [
        function(u64::MAX, Vec::new()),
        function(0, vec![call, unresolved, zero]),
    ];
    let context = context(ResourceBounds::default());
    let graph = build(&functions, &mut PassBudget::new(&context)).unwrap();
    assert_eq!(
        graph.functions,
        [VirtualAddress::new(0), VirtualAddress::new(u64::MAX)]
    );
    assert_eq!(
        graph
            .edges
            .iter()
            .map(|edge| edge.callee)
            .collect::<Vec<_>>(),
        [
            Some(VirtualAddress::new(u64::MAX)),
            None,
            Some(VirtualAddress::new(0))
        ]
    );
}

#[test]
fn graph_construction_obeys_prior_entry_memory_and_deadline_consumption() {
    let entry_context = context(ResourceBounds::builder().entry_count(1).build());
    let mut entry_budget = PassBudget::new(&entry_context);
    entry_budget.charge::<VirtualAddress>(0).unwrap();
    assert!(matches!(
        build(&[], &mut entry_budget),
        Err(PassStop::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::EntryCount,
            limit: 1,
            attempted: 2
        }))
    ));
    let bounds = ResourceBounds::default();
    let memory_context = context(bounds);
    let mut memory_budget = PassBudget::new(&memory_context);
    memory_budget
        .charge_payload(usize::try_from(bounds.limit(ResourceBound::PassMemory)).unwrap())
        .unwrap();
    assert!(matches!(
        build(&[], &mut memory_budget),
        Err(PassStop::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            ..
        }))
    ));
    let deadline_context = context(ResourceBounds::builder().pass_time_budget_ms(0).build());
    assert!(matches!(
        build(&[], &mut PassBudget::new(&deadline_context)),
        Err(PassStop::DeadlineReached)
    ));
    let healthy_context = context(bounds);
    let graph = build(&[], &mut PassBudget::new(&healthy_context)).unwrap();
    assert_eq!(graph.functions, Vec::<VirtualAddress>::new());
    assert_eq!(graph.edges, Vec::<crate::CallGraphEdge>::new());
}

#[test]
fn every_copied_resolution_path_entry_is_admitted_before_graph_copy() {
    let transfer = ControlFlowEdge::builder()
        .source(VirtualAddress::new(0))
        .target(VirtualAddress::new(0))
        .kind(EdgeKind::Call)
        .resolution(
            TransferResolution::builder()
                .path(vec![VirtualAddress::new(0), VirtualAddress::new(u64::MAX)])
                .destination(TransferDestination::Undecoded(VirtualAddress::new(
                    u64::MAX,
                )))
                .build(),
        )
        .build();
    let functions = [function(0, vec![transfer.clone()])];
    let refused_context = context(ResourceBounds::builder().entry_count(4).build());
    assert!(matches!(
        build(&functions, &mut PassBudget::new(&refused_context)),
        Err(PassStop::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::EntryCount,
            limit: 4,
            attempted: 5
        }))
    ));
    let admitted_context = context(ResourceBounds::builder().entry_count(6).build());
    let graph = build(&functions, &mut PassBudget::new(&admitted_context)).unwrap();
    assert_eq!(graph.edges.len(), 1);
    assert_eq!(graph.edges[0].transfer, transfer);
}
