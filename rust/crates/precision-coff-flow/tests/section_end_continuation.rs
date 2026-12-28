//! A fallthrough that lies exactly at the section end leaves the section as an exit.
//! A branch there remains a refusal.

mod support;

use object::SectionIndex;
use precision_coff::{CoffMaterial, CoffSectionOffset};
use precision_coff_flow::{
    CoffFlowEdgeKind, CoffFlowExitDestination, CoffFlowIssue, walk_coff_section,
};
use precision_decoder_iced_x86::IcedDecoder;
use precision_pass_host::PassBudget;
use precision_resource_bounds::ResourceBounds;

use support::{context, object};

/// Opcode of `push ebp`, a one-byte instruction that falls through.
const PUSH_EBP: u8 = 0x55;
/// Opcode of `call rel32`, followed by its four-byte displacement.
const CALL_REL32: u8 = 0xe8;
/// Displacement that returns the call to the entry at offset zero, from the end of a six-byte call sequence.
const CALL_BACK_TO_ENTRY: [u8; 4] = [0xfa, 0xff, 0xff, 0xff];
/// Opcode of `nop`, the one-byte instruction that falls through to the section end.
const NOP: u8 = 0x90;
/// Opcode of `jmp rel8`, followed by its one-byte displacement.
const JMP_REL8: u8 = 0xeb;

#[test]
fn call_continuing_at_the_section_end_leaves_the_section_as_an_exit() {
    let mut code = vec![PUSH_EBP, CALL_REL32];
    code.extend_from_slice(&CALL_BACK_TO_ENTRY);
    let bytes = object(&code, &[]);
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

    assert!(flow.refused.is_empty());
    assert_eq!(
        flow.instructions
            .keys()
            .map(|offset| offset.get())
            .collect::<Vec<_>>(),
        [0, 1]
    );
    let [exit] = flow.exits.as_slice() else {
        panic!("the continuation is one exit: {:?}", flow.exits);
    };
    assert_eq!(exit.from, CoffSectionOffset::new(1));
    assert_eq!(exit.kind, CoffFlowEdgeKind::Fallthrough);
    assert_eq!(exit.destination, CoffFlowExitDestination::SectionEnd);
}

#[test]
fn fallthrough_at_the_section_end_leaves_the_section_as_an_exit() {
    let bytes = object(&[NOP], &[]);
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

    assert!(flow.refused.is_empty());
    let [exit] = flow.exits.as_slice() else {
        panic!("the fallthrough is one exit: {:?}", flow.exits);
    };
    assert_eq!(exit.from, CoffSectionOffset::new(0));
    assert_eq!(exit.kind, CoffFlowEdgeKind::Fallthrough);
    assert_eq!(exit.destination, CoffFlowExitDestination::SectionEnd);
}

#[test]
fn branch_to_the_section_end_stays_a_refusal() {
    let bytes = object(&[JMP_REL8, 0x00], &[]);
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

    assert_eq!(flow.exits.first(), None);
    assert_eq!(
        flow.refused.get(&CoffSectionOffset::new(2)),
        Some(&CoffFlowIssue::UnbackedTarget { target: 2 })
    );
}
