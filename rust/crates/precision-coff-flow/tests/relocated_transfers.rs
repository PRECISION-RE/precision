//! Relocated direct transfers: same-section destinations are followed, others leave as typed exits.

use object::SectionIndex;
use precision_coff::{CoffMaterial, CoffReadError, CoffSectionOffset};
use precision_coff_flow::{
    CoffFlowEdgeKind, CoffFlowError, CoffFlowExit, CoffFlowExitDestination, CoffFlowIssue,
    walk_coff_section,
};
use precision_decoder_iced_x86::IcedDecoder;
use precision_pass_host::PassBudget;
use precision_resource_bounds::ResourceBounds;

mod support;

use support::{context, object, object_with_symbol};

/// Section number of the text section in the built objects.
const TEXT: i16 = 1;
/// Section number of the data section in the built objects.
const OTHER: i16 = 2;

#[test]
fn a_relocated_call_to_a_same_section_sibling_is_followed_as_a_call_relation() {
    // call at 0 with its displacement relocated to the ret at 6; the nop at 5 falls through to it.
    let bytes = object_with_symbol(
        &[0xe8, 0, 0, 0, 0, 0x90, 0xc3],
        &[(1, object::pe::IMAGE_REL_I386_REL32.0)],
        None,
        TEXT,
        6,
    );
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

    assert!(flow.edges.iter().any(|edge| {
        edge.from == CoffSectionOffset::new(0)
            && edge.target == 6
            && edge.kind == CoffFlowEdgeKind::Call
    }));
    assert_eq!(flow.exits.len(), 0);
    assert_eq!(
        flow.instructions[&CoffSectionOffset::new(0)].issues.len(),
        0
    );
    assert!(flow.instructions.contains_key(&CoffSectionOffset::new(6)));
}

#[test]
fn a_relocated_jump_into_another_section_is_a_typed_exit_with_its_ordinal() {
    // jmp at 0 relocated to offset 0x10 of the data section; the transfer is not followed.
    let bytes = object_with_symbol(
        &[0xe9, 0, 0, 0, 0, 0xc3],
        &[(1, object::pe::IMAGE_REL_I386_REL32.0)],
        Some(&[0; 0x20]),
        OTHER,
        0x10,
    );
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

    assert_eq!(
        flow.exits,
        vec![CoffFlowExit {
            from: CoffSectionOffset::new(0),
            ordinal: Some(0),
            kind: CoffFlowEdgeKind::Branch,
            destination: CoffFlowExitDestination::SectionOffset {
                section: SectionIndex(2),
                offset: CoffSectionOffset::new(0x10),
            },
        }]
    );
    assert!(matches!(
        flow.instructions[&CoffSectionOffset::new(0)]
            .issues
            .as_slice(),
        [CoffFlowIssue::RelocatedTransfer { .. }]
    ));
    assert_eq!(flow.instructions.len(), 1);
}

#[test]
fn a_relocated_conditional_jump_to_an_undefined_symbol_keeps_its_fallthrough() {
    // jz rel32 at 0 relocated to an undefined symbol; the nop at 6 is its fallthrough.
    let bytes = object(
        &[0x0f, 0x84, 0, 0, 0, 0, 0x90, 0xc3],
        &[(2, object::pe::IMAGE_REL_I386_REL32.0)],
    );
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

    assert_eq!(
        flow.exits,
        vec![CoffFlowExit {
            from: CoffSectionOffset::new(0),
            ordinal: Some(0),
            kind: CoffFlowEdgeKind::Branch,
            destination: CoffFlowExitDestination::External,
        }]
    );
    assert!(flow.instructions.contains_key(&CoffSectionOffset::new(6)));
    assert!(flow.instructions.contains_key(&CoffSectionOffset::new(7)));
}

#[test]
fn a_relocated_transfer_to_an_absent_section_is_a_source_refusal() {
    // jmp rel32 at 0 relocated to a symbol of section 3, which the object does not have; the read fails.
    let bytes = object_with_symbol(
        &[0xe9, 0, 0, 0, 0, 0xc3],
        &[(1, object::pe::IMAGE_REL_I386_REL32.0)],
        None,
        3,
        0,
    );
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget).unwrap();

    let result = walk_coff_section()
        .material(&material)
        .decoder(&IcedDecoder)
        .section(SectionIndex(1))
        .entry(CoffSectionOffset::new(0))
        .budget(&mut budget)
        .call();

    match result {
        Err(CoffFlowError::Source(CoffReadError::SectionIndex { section })) => {
            assert_eq!(section, SectionIndex(3));
        }
        other => panic!("{:?}", other.map(|flow| flow.exits)),
    }
}
