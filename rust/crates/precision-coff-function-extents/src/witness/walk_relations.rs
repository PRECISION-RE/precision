use precision_coff::CoffSectionOffset;
use precision_coff_flow::{
    CoffFieldDestination, CoffFlowEdgeKind, CoffRelocatedField, CoffRootedFlow,
};

use crate::{CoffWitnessDestination, CoffWitnessField, CoffWitnessRelation, CoffWitnessSpot};

/// The relations of one walk that the witness lists.
///
/// They are cross-root entries, call relations, table slots and the displacement fields that name each table.
pub(crate) fn walk_relations(flow: &CoffRootedFlow<'_, '_, '_>) -> Vec<CoffWitnessRelation> {
    let mut relations = Vec::new();
    for entry in &flow.cross_root_entries {
        relations.push(CoffWitnessRelation::CrossRootEntry {
            from: entry.from,
            target: entry.target,
            kind: entry.kind,
        });
    }
    for edge in &flow.edges {
        if edge.kind != CoffFlowEdgeKind::Call {
            continue;
        }
        let target = CoffSectionOffset::new(u32::try_from(edge.target).unwrap_or(u32::MAX));
        relations.push(CoffWitnessRelation::Call {
            from: edge.from,
            target,
        });
    }
    for table in &flow.tables {
        let dispatch = spot(flow, flow.section.index, table.from);
        relations.push(CoffWitnessRelation::DispatchDisplacement {
            dispatch,
            field: field(flow, &table.displacement),
        });
        for slot in &table.slots {
            relations.push(CoffWitnessRelation::TableSlot {
                dispatch,
                slot: field(flow, slot),
            });
        }
    }
    for map in &flow.byte_maps {
        relations.push(CoffWitnessRelation::ByteMapDisplacement {
            load: spot(flow, flow.section.index, map.from),
            field: field(flow, &map.displacement),
        });
    }
    relations
}

/// The witness location of an offset of `section`: relative to the root entry inside the walked section.
fn spot(
    flow: &CoffRootedFlow<'_, '_, '_>,
    section: object::SectionIndex,
    offset: CoffSectionOffset,
) -> CoffWitnessSpot {
    if section == flow.section.index {
        CoffWitnessSpot::FromEntry(i64::from(offset.get()) - i64::from(flow.entry.get()))
    } else {
        CoffWitnessSpot::InSection { section, offset }
    }
}

/// The witness form of one relocated field the walk evaluated.
fn field(flow: &CoffRootedFlow<'_, '_, '_>, relocated: &CoffRelocatedField) -> CoffWitnessField {
    CoffWitnessField {
        place: spot(flow, relocated.section, relocated.offset),
        relocation_type: relocated.relocation_type,
        stored: relocated.stored,
        destination: match relocated.destination {
            CoffFieldDestination::SectionOffset { section, offset } => {
                CoffWitnessDestination::Spot(spot(flow, section, offset))
            }
            CoffFieldDestination::External => CoffWitnessDestination::External,
            CoffFieldDestination::Unresolved => CoffWitnessDestination::Unresolved,
        },
    }
}
