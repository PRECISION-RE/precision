//! Original rooted source traversal, relocation correspondence and refusal boundaries.

use object::SectionIndex;
use precision_coff::{CoffMaterial, CoffSectionOffset};
use precision_coff_flow::{CoffFlowEdgeKind, CoffFlowError, CoffFlowIssue, walk_coff_section};
use precision_decoder::{DecodeError, DecodedInstruction, Decoder, TypedInstruction};
use precision_decoder_iced_x86::IcedDecoder;
use precision_fixtures::DATA_CHARACTERISTICS;
use precision_pass_host::PassBudget;
use precision_resource_bounds::ResourceBounds;

mod support;

use support::{context, object};

#[test]
fn pre_entry_return_block_is_reachable_without_absorbing_padding() {
    let mut code = vec![0x90; 16];
    code[..5].copy_from_slice(&[0x8d, 0x42, 0xff, 0x5b, 0xc3]);
    code.extend_from_slice(&[0x75, 0xee, 0xc3]);
    let bytes = object(&code, &[]);
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget).unwrap();
    let flow = walk_coff_section()
        .material(&material)
        .decoder(&IcedDecoder)
        .section(SectionIndex(1))
        .entry(CoffSectionOffset::new(16))
        .budget(&mut budget)
        .call()
        .unwrap();
    assert_eq!(
        flow.instructions
            .keys()
            .map(|offset| offset.get())
            .collect::<Vec<_>>(),
        [0, 3, 4, 16, 18]
    );
    assert!(flow.refused.is_empty());
    assert_eq!(
        flow.instructions[&CoffSectionOffset::new(0)].bytes,
        &code[..3]
    );
    assert!(std::ptr::eq(flow.material, &raw const material));
}

#[test]
fn unreachable_pointer_table_and_callee_are_not_swept() {
    let bytes = object(&[0xe8, 1, 0, 0, 0, 0xc3, 0xc3, 0, 0, 0, 0], &[]);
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
    assert_eq!(flow.instructions.len(), 2);
    assert!(!flow.attempted.contains(&CoffSectionOffset::new(6)));
    assert!(
        flow.edges
            .iter()
            .any(|edge| edge.kind == CoffFlowEdgeKind::Call && edge.target == 6)
    );
}

#[test]
fn cycles_terminate_and_interior_targets_remain_refused() {
    for code in [&[0xeb, 0xfe][..], &[0x75, 1, 0xb8, 0, 0, 0, 0, 0xc3]] {
        let bytes = object(code, &[]);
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
        if code.len() == 2 {
            assert_eq!(flow.attempted.len(), 1);
            assert_eq!(flow.instructions.len(), 1);
        } else {
            assert_eq!(
                flow.refused[&CoffSectionOffset::new(3)],
                CoffFlowIssue::InstructionInterior {
                    target: CoffSectionOffset::new(3),
                    owner: CoffSectionOffset::new(2),
                }
            );
        }
    }
}

#[test]
fn backwards_overlap_is_reported_without_admitting_conflicting_bytes() {
    let bytes = object(&[0xb8, 0, 0, 0, 0x75, 0xfa, 0xc3], &[]);
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget).unwrap();
    let flow = walk_coff_section()
        .material(&material)
        .decoder(&IcedDecoder)
        .section(SectionIndex(1))
        .entry(CoffSectionOffset::new(4))
        .budget(&mut budget)
        .call()
        .unwrap();
    assert_eq!(
        flow.refused[&CoffSectionOffset::new(0)],
        CoffFlowIssue::InstructionOverlap {
            owner: CoffSectionOffset::new(4),
        }
    );
    assert_eq!(flow.instructions.len(), 2);
}

#[test]
fn relocation_operand_correspondence_prevents_placeholder_branch_following() {
    for (offset, typ, expected_fallthrough) in [(1, 0x14, true), (0, 0x6, false), (1, 0x777, false)]
    {
        let bytes = object(&[0xe8, 0, 0, 0, 0, 0xc3], &[(offset, typ)]);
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
        assert_eq!(flow.source_relocations.len(), 1);
        assert!(
            !flow
                .edges
                .iter()
                .any(|edge| edge.kind == CoffFlowEdgeKind::Call)
        );
        assert_eq!(
            flow.instructions.contains_key(&CoffSectionOffset::new(5)),
            expected_fallthrough
        );
        if typ == 0x777 {
            assert_eq!(
                flow.refused[&CoffSectionOffset::new(0)],
                CoffFlowIssue::UnknownRelocationWidth { ordinal: 0 }
            );
        } else {
            let first = &flow.instructions[&CoffSectionOffset::new(0)];
            assert_eq!(first.relocations.len(), 1);
            if offset == 0 {
                assert_eq!(
                    first.issues,
                    [CoffFlowIssue::RelocationOperandMismatch { ordinal: 0 }]
                );
            } else {
                assert!(matches!(
                    first.issues.as_slice(),
                    [CoffFlowIssue::RelocatedTransfer { .. }]
                ));
            }
        }
    }
}

#[test]
fn outside_and_decode_refusals_are_distinct_inspectable_destinations() {
    for (code, expected_offset, decode) in [(&[0xeb, 0x7f][..], 129, false), (&[0x0f], 0, true)] {
        let bytes = object(code, &[]);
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
        let issue = flow.refused[&CoffSectionOffset::new(expected_offset)];
        if decode {
            assert!(matches!(
                issue,
                CoffFlowIssue::Decode(DecodeError::Truncated)
            ));
        } else {
            assert_eq!(issue, CoffFlowIssue::UnbackedTarget { target: 129 });
        }
    }
}

#[derive(Debug)]
struct MissingSemantics;

impl Decoder for MissingSemantics {
    fn name(&self) -> &'static str {
        "missing-semantics"
    }
    fn decode(
        &self,
        bytes: &[u8],
        address: precision_binary_model::VirtualAddress,
    ) -> Result<DecodedInstruction, DecodeError> {
        IcedDecoder.decode(bytes, address)
    }
    fn decode_typed(
        &self,
        bytes: &[u8],
        address: precision_binary_model::VirtualAddress,
    ) -> Result<TypedInstruction, DecodeError> {
        Ok(TypedInstruction::builder()
            .length(IcedDecoder.decode_typed(bytes, address)?.length())
            .build())
    }
}

#[test]
fn unsupported_semantics_do_not_manufacture_a_continuation() {
    let bytes = object(&[0x90, 0xc3], &[]);
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget).unwrap();
    let flow = walk_coff_section()
        .material(&material)
        .decoder(&MissingSemantics)
        .section(SectionIndex(1))
        .entry(CoffSectionOffset::new(0))
        .budget(&mut budget)
        .call()
        .unwrap();
    assert_eq!(flow.instructions.len(), 1);
    assert_eq!(
        flow.instructions[&CoffSectionOffset::new(0)].issues,
        [CoffFlowIssue::UnknownControlFlow]
    );
    assert_eq!(flow.edges, []);
}

#[test]
fn source_machine_and_original_spent_budget_are_not_replaced() {
    let mut bytes = object(&[0x90, 0xc3], &[]);
    bytes[..2].copy_from_slice(&0x8664_u16.to_le_bytes());
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget).unwrap();
    assert!(matches!(
        walk_coff_section()
            .material(&material)
            .decoder(&IcedDecoder)
            .section(SectionIndex(1))
            .entry(CoffSectionOffset::new(0))
            .budget(&mut budget)
            .call(),
        Err(CoffFlowError::Machine { .. })
    ));
    let bytes = object(&[0x90, 0xc3], &[]);
    let material = CoffMaterial::parse(&bytes, &mut budget).unwrap();
    let tight = context(ResourceBounds::builder().entry_count(1).build());
    let mut spent = PassBudget::new(&tight);
    spent.charge::<u8>(0).unwrap();
    assert!(
        walk_coff_section()
            .material(&material)
            .decoder(&IcedDecoder)
            .section(SectionIndex(1))
            .entry(CoffSectionOffset::new(0))
            .budget(&mut spent)
            .call()
            .is_err()
    );
    let expired = context(ResourceBounds::builder().pass_time_budget_ms(0).build());
    assert!(
        walk_coff_section()
            .material(&material)
            .decoder(&IcedDecoder)
            .section(SectionIndex(1))
            .entry(CoffSectionOffset::new(0))
            .budget(&mut PassBudget::new(&expired))
            .call()
            .is_err()
    );
}

#[test]
fn unresolved_transfers_preserve_only_architectural_call_fallthrough() {
    for (code, expected) in [
        (&[0xff, 0xd0, 0xc3][..], 2),
        (&[0xff, 0xe0, 0xc3], 1),
        (&[0xcd, 0x03, 0xc3], 1),
        (&[0x0f, 0x0b, 0xc3], 1),
        (&[0xea, 0, 0, 0, 0, 0, 0, 0xc3], 1),
    ] {
        let bytes = object(code, &[]);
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
        assert_eq!(flow.instructions.len(), expected);
        assert!(matches!(
            flow.instructions[&CoffSectionOffset::new(0)]
                .issues
                .as_slice(),
            [CoffFlowIssue::UnresolvedTransfer { .. }]
        ));
    }
}

#[test]
fn queue_memory_and_section_admission_refuse_with_the_original_cause() {
    let bytes = object(&[0x75, 1, 0xc3, 0xc3], &[]);
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget).unwrap();
    for bounds in [
        ResourceBounds::builder().queue_length(1).build(),
        ResourceBounds::builder().pass_memory_bytes(1).build(),
    ] {
        let ctx = context(bounds);
        assert!(matches!(
            walk_coff_section()
                .material(&material)
                .decoder(&IcedDecoder)
                .section(SectionIndex(1))
                .entry(CoffSectionOffset::new(0))
                .budget(&mut PassBudget::new(&ctx))
                .call(),
            Err(CoffFlowError::Budget(_))
        ));
    }
    let error = walk_coff_section()
        .material(&material)
        .decoder(&IcedDecoder)
        .section(SectionIndex(2))
        .entry(CoffSectionOffset::new(0))
        .budget(&mut budget)
        .call()
        .unwrap_err();
    assert!(matches!(error, CoffFlowError::Source(_)));
    assert!(std::error::Error::source(&error).is_some());
    let mut bytes = object(&[0xc3], &[]);
    bytes[56..60].copy_from_slice(&DATA_CHARACTERISTICS.to_le_bytes());
    let material = CoffMaterial::parse(&bytes, &mut budget).unwrap();
    assert!(matches!(
        walk_coff_section()
            .material(&material)
            .decoder(&IcedDecoder)
            .section(SectionIndex(1))
            .entry(CoffSectionOffset::new(0))
            .budget(&mut budget)
            .call(),
        Err(CoffFlowError::NonExecutable { .. })
    ));
    let mut bytes = object(&[], &[]);
    bytes[40..44].copy_from_slice(&0_u32.to_le_bytes());
    let material = CoffMaterial::parse(&bytes, &mut budget).unwrap();
    assert!(matches!(
        walk_coff_section()
            .material(&material)
            .decoder(&IcedDecoder)
            .section(SectionIndex(1))
            .entry(CoffSectionOffset::new(0))
            .budget(&mut budget)
            .call(),
        Err(CoffFlowError::UnbackedSection { .. })
    ));
}

#[test]
fn duplicate_operand_relocations_remain_original_but_stop_flow() {
    let bytes = object(&[0xe8, 0, 0, 0, 0, 0xc3], &[(1, 0x14), (1, 0x14)]);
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
    let first = &flow.instructions[&CoffSectionOffset::new(0)];
    assert_eq!(first.relocations.len(), 2);
    assert_eq!(
        first.issues,
        [CoffFlowIssue::OverlappingRelocations {
            first: 0,
            second: 1
        }]
    );
    assert_eq!(flow.edges, []);
}

#[test]
fn nested_relocation_overlap_names_the_actual_covering_field() {
    let bytes = object(
        &[0xc7, 0x05, 0, 0, 0, 0, 0, 0, 0, 0, 0xc3],
        &[(2, 0x6), (3, 0xa), (5, 0xa)],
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
    let first = &flow.instructions[&CoffSectionOffset::new(0)];
    assert!(
        first
            .issues
            .contains(&CoffFlowIssue::OverlappingRelocations {
                first: 0,
                second: 2
            })
    );
    assert!(
        !first
            .issues
            .contains(&CoffFlowIssue::OverlappingRelocations {
                first: 1,
                second: 2
            })
    );
}
