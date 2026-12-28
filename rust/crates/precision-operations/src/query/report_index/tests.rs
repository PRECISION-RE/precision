use std::collections::BTreeSet;

use precision_binary_model::VirtualAddress;
use precision_cpp::{VirtualMethodIndex, VirtualMethodSlot, VirtualTable, VirtualTableBoundary};
use precision_decoder::AddressOperandKind;
use precision_static_analysis::{
    BasicBlock, ControlFlowEdge, DataReference, EdgeKind, FunctionCandidate, StaticAnalysis,
};

use super::{ReportIndex, ReportReference};
use crate::query::ReferenceKind;

const fn address(value: u64) -> VirtualAddress {
    VirtualAddress::new(value)
}

fn edge(source: u64, kind: EdgeKind, target: Option<u64>, slot: Option<u64>) -> ControlFlowEdge {
    ControlFlowEdge::builder()
        .source(address(source))
        .maybe_target(target.map(address))
        .maybe_pointer_slot(slot.map(address))
        .kind(kind)
        .build()
}

fn data(source: u64, target: u64, kind: AddressOperandKind) -> DataReference {
    DataReference::builder()
        .source(address(source))
        .target(address(target))
        .kind(kind)
        .build()
}

fn function(entry: u64, blocks: &[(u64, u64)]) -> FunctionCandidate {
    FunctionCandidate::builder()
        .entry(address(entry))
        .evidence(Vec::new())
        .blocks(
            blocks
                .iter()
                .map(|&(start, end)| {
                    BasicBlock::builder()
                        .start(address(start))
                        .end_exclusive(address(end))
                        .successors(Vec::new())
                        .build()
                })
                .collect(),
        )
        .build()
}

/// A call through a slot with its memory operand, a fall-through, an unresolved call and an immediate.
fn report() -> StaticAnalysis {
    StaticAnalysis::builder()
        .functions(vec![
            function(0x10, &[(0x10, 0x20), (0x30, 0x40)]),
            function(0x18, &[(0x18, 0x1c), (0x30, 0x40)]),
        ])
        .references(vec![
            edge(0x10, EdgeKind::IndirectCall, None, Some(0x900)),
            edge(0x10, EdgeKind::Fallthrough, Some(0x16), None),
            edge(0x12, EdgeKind::IndirectCall, None, None),
            edge(0x14, EdgeKind::Return, None, None),
        ])
        .diagnostics(Vec::new())
        .data_references(vec![
            data(0x10, 0x900, AddressOperandKind::Memory),
            data(0x16, 0x900, AddressOperandKind::Immediate),
        ])
        .build()
}

const fn row(
    source: u64,
    destination: Option<u64>,
    transfer: Option<ReferenceKind>,
    data: Option<ReferenceKind>,
) -> ReportReference {
    let destination = match destination {
        Some(destination) => Some(address(destination)),
        None => None,
    };
    ReportReference {
        source: address(source),
        destination,
        transfer,
        data,
    }
}

const SLOT_CALL: ReportReference = row(
    0x10,
    Some(0x900),
    Some(ReferenceKind::CallThroughSlot),
    Some(ReferenceKind::DataMemory),
);

#[test]
fn a_slot_transfer_and_its_memory_operand_are_one_row() {
    let index = ReportIndex::new(&report());

    assert_eq!(index.of_source(address(0x10)), [SLOT_CALL]);
    assert_eq!(
        index.to_destination(address(0x900)).collect::<Vec<_>>(),
        [
            SLOT_CALL,
            row(0x16, Some(0x900), None, Some(ReferenceKind::DataImmediate)),
        ]
    );
    assert_eq!(SLOT_CALL.kind(), ReferenceKind::CallThroughSlot);
}

#[test]
fn a_transfer_without_destination_is_a_row_and_a_return_is_none() {
    let index = ReportIndex::new(&report());

    assert_eq!(
        index.of_source(address(0x12)),
        [row(0x12, None, Some(ReferenceKind::UnresolvedCall), None)]
    );
    assert_eq!(index.of_source(address(0x14)).len(), 0);
    assert!(index.to_destination(address(0x16)).next().is_none());
}

#[test]
fn a_dispatch_with_cases_is_no_unknown_jump_and_a_table_slot_is_a_pointer() {
    let mut report = report();
    report.references = vec![
        edge(0x20, EdgeKind::IndirectJump, None, None),
        edge(0x20, EdgeKind::SwitchCase, Some(0x40), None),
        edge(0x22, EdgeKind::IndirectJump, None, None),
    ];
    report.data_references = Vec::new();
    report.virtual_tables = vec![
        VirtualTable::builder()
            .address(address(0x800))
            .methods(vec![
                VirtualMethodSlot::builder()
                    .index(VirtualMethodIndex::new(0))
                    .slot(address(0x800))
                    .target(address(0x10))
                    .build(),
            ])
            .boundary(VirtualTableBoundary::MappingEnd {
                slot: address(0x804),
            })
            .build(),
    ];

    let index = ReportIndex::new(&report);

    assert_eq!(
        index.of_source(address(0x20)),
        [row(0x20, Some(0x40), Some(ReferenceKind::SwitchCase), None)]
    );
    assert_eq!(
        index.of_source(address(0x22)),
        [row(0x22, None, Some(ReferenceKind::UnresolvedJump), None)]
    );
    assert_eq!(
        index.of_source(address(0x800)),
        [row(0x800, Some(0x10), None, Some(ReferenceKind::TableSlot))]
    );
}

#[test]
fn an_address_is_held_by_every_function_sharing_its_block() {
    let index = ReportIndex::new(&report());

    assert_eq!(index.holding(address(0x10)), [address(0x10)]);
    assert_eq!(index.holding(address(0x1a)), [address(0x10), address(0x18)]);
    assert_eq!(index.holding(address(0x3f)), [address(0x10), address(0x18)]);
    assert_eq!(index.holding(address(0x20)).len(), 0);
    assert_eq!(index.holding(address(0x0f)).len(), 0);
    assert_eq!(
        index.block_starts(address(0x3f)),
        BTreeSet::from([address(0x30)])
    );
}
