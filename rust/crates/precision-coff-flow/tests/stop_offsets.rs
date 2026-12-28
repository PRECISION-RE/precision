//! Caller-supplied stop offsets: transfers that reach another root's offset are recorded, not walked.

use std::collections::BTreeSet;

use object::SectionIndex;
use precision_coff::{CoffMaterial, CoffSectionOffset};
use precision_coff_flow::{CoffCrossRootEntry, CoffFlowEdgeKind, walk_coff_section};
use precision_decoder_iced_x86::IcedDecoder;
use precision_pass_host::PassBudget;
use precision_resource_bounds::ResourceBounds;

mod support;

use support::{context, object};

fn stop(offset: u32) -> BTreeSet<CoffSectionOffset> {
    BTreeSet::from([CoffSectionOffset::new(offset)])
}

fn entry(from: u32, target: u32, kind: CoffFlowEdgeKind) -> CoffCrossRootEntry {
    CoffCrossRootEntry {
        from: CoffSectionOffset::new(from),
        target: CoffSectionOffset::new(target),
        kind,
    }
}

#[test]
fn a_fallthrough_into_a_stop_offset_is_recorded_and_not_walked() {
    let bytes = object(&[0x90, 0x90, 0xc3], &[]);
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget).unwrap();

    let flow = walk_coff_section()
        .material(&material)
        .decoder(&IcedDecoder)
        .section(SectionIndex(1))
        .entry(CoffSectionOffset::new(0))
        .stops(stop(1))
        .budget(&mut budget)
        .call()
        .unwrap();

    assert_eq!(
        flow.instructions
            .keys()
            .map(|offset| offset.get())
            .collect::<Vec<_>>(),
        vec![0]
    );
    assert_eq!(
        flow.cross_root_entries,
        vec![entry(0, 1, CoffFlowEdgeKind::Fallthrough)]
    );
    assert!(!flow.attempted.contains(&CoffSectionOffset::new(1)));
}

#[test]
fn a_branch_and_a_fallthrough_into_a_stop_keep_their_own_kinds() {
    // jz +2 targets offset 4; the nops at 2 and 3 fall through to the ret at 4.
    let bytes = object(&[0x74, 0x02, 0x90, 0x90, 0xc3], &[]);
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget).unwrap();

    let flow = walk_coff_section()
        .material(&material)
        .decoder(&IcedDecoder)
        .section(SectionIndex(1))
        .entry(CoffSectionOffset::new(0))
        .stops(stop(4))
        .budget(&mut budget)
        .call()
        .unwrap();

    assert_eq!(
        flow.instructions
            .keys()
            .map(|offset| offset.get())
            .collect::<Vec<_>>(),
        vec![0, 2, 3]
    );
    assert_eq!(
        flow.cross_root_entries,
        vec![
            entry(0, 4, CoffFlowEdgeKind::Branch),
            entry(3, 4, CoffFlowEdgeKind::Fallthrough),
        ]
    );
}

#[test]
fn a_call_continuation_into_a_stop_is_recorded_while_the_call_stays_a_relation() {
    // call +0 targets offset 5, which is also the continuation of the call.
    let bytes = object(&[0xe8, 0x00, 0x00, 0x00, 0x00, 0xc3], &[]);
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget).unwrap();

    let flow = walk_coff_section()
        .material(&material)
        .decoder(&IcedDecoder)
        .section(SectionIndex(1))
        .entry(CoffSectionOffset::new(0))
        .stops(stop(5))
        .budget(&mut budget)
        .call()
        .unwrap();

    assert!(flow.edges.iter().any(|edge| {
        edge.from == CoffSectionOffset::new(0)
            && edge.target == 5
            && edge.kind == CoffFlowEdgeKind::Call
    }));
    assert_eq!(
        flow.cross_root_entries,
        vec![entry(0, 5, CoffFlowEdgeKind::Fallthrough)]
    );
    assert_eq!(flow.instructions.len(), 1);
}

#[test]
fn without_stops_the_same_code_is_walked_to_its_end() {
    let bytes = object(&[0x90, 0x90, 0xc3], &[]);
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget).unwrap();

    let flow = walk_coff_section()
        .material(&material)
        .decoder(&IcedDecoder)
        .section(SectionIndex(1))
        .entry(CoffSectionOffset::new(0))
        .budget(&mut budget)
        .call()
        .unwrap();

    assert_eq!(flow.instructions.len(), 3);
    assert_eq!(flow.cross_root_entries.len(), 0);
}
