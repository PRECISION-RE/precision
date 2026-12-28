//! Recursive control flow and resource bounds on synthetic PE32 images.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "synthetic binary fixtures and assertions"
)]

mod support;

use precision_binary_model::VirtualAddress;
use precision_decoder::{DecodeError, Decoder};
use precision_decoder_iced_x86::IcedDecoder;
use precision_decoder_yaxpeax_x86::YaxpeaxDecoder;
use precision_fixtures::{SMALL_IMAGE_TEXT_ADDRESS, import_thunk_image, small_image};
use precision_loader::Loader;
use precision_loader_object::ObjectLoader;
use precision_pass_host::{Pass, PassBudget, PassIdentity, PassStop};
use precision_resource_bounds::ResourceBounds;
use precision_static_analysis::{
    AnalysisDiagnosticKind, EdgeKind, RecursiveAnalysis, SeedOrigin, StaticAnalysis,
};
use std::{collections::BTreeSet, time::Duration};

fn address(offset: u64) -> VirtualAddress {
    VirtualAddress::new(SMALL_IMAGE_TEXT_ADDRESS + offset)
}

fn initializer_image() -> Vec<u8> {
    let mut bytes = import_thunk_image();
    bytes[0x200..0x218].fill(0xcc);
    bytes[0x200..0x210].copy_from_slice(&[
        0x68, 0xac, 0x11, 0x40, 0, 0x68, 0xa0, 0x11, 0x40, 0, 0xe8, 9, 0, 0, 0, 0xc3,
    ]);
    bytes[0x382..0x38e].copy_from_slice(b"_initterm_e\0");
    bytes[0x3a0..0x3ac].copy_from_slice(&[0, 0, 0, 0, 0x40, 0x10, 0x40, 0, 0, 0, 0, 0]);
    bytes[0x240..0x246].copy_from_slice(&[0xe8, 0x1b, 0, 0, 0, 0xc3]);
    bytes[0x260] = 0xc3;
    bytes
}

#[test]
fn crt_initializer_tables_discover_frameless_callbacks_without_fabricated_call_edges() {
    let bytes = initializer_image();
    let analysis = run_image(&bytes, &[], ResourceBounds::default(), &IcedDecoder, None).unwrap();
    assert!(
        analysis
            .functions
            .iter()
            .any(|function| function.entry == address(0x40))
    );
    assert!(
        analysis
            .functions
            .iter()
            .any(|function| function.entry == address(0x60))
    );
    assert!(analysis.functions.iter().any(|function| {
        function.entry == address(0x40)
            && function.evidence.iter().any(|evidence| {
                evidence.origin == SeedOrigin::InitializerTable
                    && evidence.source == Some(address(0x1a4))
            })
    }));
    let graph = analysis.call_graph.as_ref().unwrap();
    assert!(
        graph
            .edges
            .iter()
            .any(|edge| edge.caller == address(0x40) && edge.callee == Some(address(0x60)))
    );
    assert!(
        !graph
            .edges
            .iter()
            .any(|edge| edge.caller == address(0) && edge.callee == Some(address(0x40)))
    );
    support::assert_native_report_round_trip(&analysis).unwrap();
}

#[test]
fn initializer_discovery_accepts_both_crt_names_and_direct_or_indirect_import_calls() {
    for name in [&b"_initterm_e\0"[..], &b"_initterm\0"[..]] {
        for indirect in [false, true] {
            let mut bytes = initializer_image();
            bytes[0x382..0x38e].fill(0);
            bytes[0x382..0x382 + name.len()].copy_from_slice(name);
            if indirect {
                bytes[0x20a..0x211].copy_from_slice(&[0xff, 0x15, 0x50, 0x11, 0x40, 0, 0xc3]);
            }
            let analysis =
                run_image(&bytes, &[], ResourceBounds::default(), &IcedDecoder, None).unwrap();
            assert!(analysis.functions.iter().any(|function| {
                function.entry == address(0x40)
                    && function
                        .evidence
                        .iter()
                        .any(|evidence| evidence.origin == SeedOrigin::InitializerTable)
            }));
        }
    }
}

#[test]
fn invalid_initializer_bounds_and_unknown_imports_do_not_seed_callbacks() {
    for (start, end) in [
        (0x0040_11ac_u32, 0x0040_11a0_u32),
        (0x0040_11a1, 0x0040_11ac),
        (0x0040_11a0, 0x0040_11ab),
        (0x0040_11a0, 0x0040_1204),
        (0xffff_fff8, 0xffff_fffc),
        (0x0040_11a0, 0x0040_11a0),
    ] {
        let mut bytes = initializer_image();
        bytes[0x201..0x205].copy_from_slice(&end.to_le_bytes());
        bytes[0x206..0x20a].copy_from_slice(&start.to_le_bytes());
        let analysis =
            run_image(&bytes, &[], ResourceBounds::default(), &IcedDecoder, None).unwrap();
        assert!(
            !analysis.functions.iter().any(|function| function
                .evidence
                .iter()
                .any(|evidence| evidence.origin == SeedOrigin::InitializerTable)),
            "{start:x}..{end:x}"
        );
    }
    let mut bytes = initializer_image();
    bytes[0x382..0x38e].copy_from_slice(b"ExitProcess\0");
    let analysis = run_image(&bytes, &[], ResourceBounds::default(), &IcedDecoder, None).unwrap();
    assert!(
        !analysis
            .functions
            .iter()
            .any(|function| function.entry == address(0x40))
    );
}

#[test]
fn initializer_argument_bypasses_and_nonadjacent_pushes_supply_no_table_evidence() {
    let mut nonadjacent = initializer_image();
    nonadjacent[0x20a..0x211].copy_from_slice(&[0x90, 0xe8, 8, 0, 0, 0, 0xc3]);
    let mut subword = initializer_image();
    subword[0x200..0x205].copy_from_slice(&[0x66, 0x68, 0xac, 0x11, 0x90]);
    let mut bypass = initializer_image();
    bypass[0x280..0x285].copy_from_slice(&[0xe9, 0x85, 0xff, 0xff, 0xff]);
    for (bytes, entries) in [
        (nonadjacent, vec![]),
        (subword, vec![]),
        (bypass, vec![address(0x80)]),
        (initializer_image(), vec![address(5)]),
        (initializer_image(), vec![address(10)]),
    ] {
        let analysis = run_image(
            &bytes,
            &entries,
            ResourceBounds::default(),
            &IcedDecoder,
            None,
        )
        .unwrap();
        assert!(!analysis.functions.iter().any(|function| {
            function
                .evidence
                .iter()
                .any(|evidence| evidence.origin == SeedOrigin::InitializerTable)
        }));
    }
}

#[test]
fn initializer_targets_exclude_instruction_interiors_and_preserve_independent_roots() {
    for target in [
        0x0040_1001_u32,
        0x0040_1100,
        0x0040_1150,
        0x0040_0000,
        0xffff_ffff,
    ] {
        let mut bytes = initializer_image();
        bytes[0x3a4..0x3a8].copy_from_slice(&target.to_le_bytes());
        let analysis =
            run_image(&bytes, &[], ResourceBounds::default(), &IcedDecoder, None).unwrap();
        assert!(
            !analysis.functions.iter().any(|function| function
                .evidence
                .iter()
                .any(|evidence| evidence.origin == SeedOrigin::InitializerTable)),
            "{target:x}"
        );
    }
    let mut bytes = initializer_image();
    bytes[0x3a4..0x3a8].copy_from_slice(&0x0040_1001_u32.to_le_bytes());
    let analysis = run_image(
        &bytes,
        &[address(1)],
        ResourceBounds::default(),
        &IcedDecoder,
        None,
    )
    .unwrap();
    assert!(analysis.functions.iter().any(|function| {
        function.entry == address(1)
            && function
                .evidence
                .iter()
                .any(|evidence| evidence.origin == SeedOrigin::User)
    }));
}

#[test]
fn unreachable_declared_import_thunks_are_hypotheses_without_pointer_dereferencing() {
    let mut bytes = import_thunk_image();
    bytes[0x200..0x218].fill(0xcc);
    bytes[0x200] = 0xc3;
    let analysis = run_image(&bytes, &[], ResourceBounds::default(), &IcedDecoder, None).unwrap();
    assert_eq!(
        analysis
            .functions
            .iter()
            .map(|function| function.entry)
            .collect::<Vec<_>>(),
        [address(0), address(0x18)]
    );
    assert!(
        analysis.functions[1]
            .evidence
            .iter()
            .any(|evidence| evidence.origin == SeedOrigin::ImportThunk
                && evidence.source == Some(address(0x150)))
    );
    let transfer = analysis
        .references
        .iter()
        .find(|edge| edge.source == address(0x18))
        .unwrap();
    assert_eq!(transfer.kind, EdgeKind::IndirectJump);
    assert_eq!(transfer.target, None);
    assert_eq!(transfer.pointer_slot, Some(address(0x150)));
    let resolution = transfer.resolution.as_ref().unwrap();
    assert_eq!(resolution.path, [address(0x18)]);
    assert_eq!(
        resolution.destination,
        precision_static_analysis::TransferDestination::ImportSlot(address(0x150))
    );
    let graph = analysis.call_graph.as_ref().unwrap();
    assert_eq!(graph.functions, [address(0), address(0x18)]);
    assert_eq!(
        graph.edges,
        Vec::<precision_static_analysis::CallGraphEdge>::new()
    );
    support::assert_native_report_round_trip(&analysis).unwrap();
}

#[test]
fn enter_bytes_inside_an_unreachable_import_slot_displacement_are_not_separate_roots() {
    let mut bytes = import_thunk_image();
    bytes[0x200..0x218].fill(0xcc);
    bytes[0x200] = 0xc3;
    bytes[0x310..0x314].copy_from_slice(&0x11c8_u32.to_le_bytes());
    bytes[0x3c8..0x3cc].copy_from_slice(&0x0040_1020_u32.to_le_bytes());
    bytes[0x3cc..0x3d0].copy_from_slice(&0x0040_1020_u32.to_le_bytes());
    bytes[0x218..0x21e].copy_from_slice(&[0xff, 0x25, 0xc8, 0x11, 0x40, 0]);
    for (entries, expected) in [
        (Vec::new(), vec![address(0), address(0x18)]),
        (
            vec![address(0x1a)],
            vec![address(0), address(0x18), address(0x1a)],
        ),
    ] {
        let analysis = run_image(
            &bytes,
            &entries,
            ResourceBounds::default(),
            &IcedDecoder,
            None,
        )
        .unwrap();
        assert_eq!(
            analysis
                .functions
                .iter()
                .map(|function| function.entry)
                .collect::<Vec<_>>(),
            expected
        );
        assert!(analysis.functions.iter().any(|function| {
            function.entry == address(0x18)
                && function.evidence.iter().any(|evidence| {
                    evidence.origin == SeedOrigin::ImportThunk
                        && evidence.source == Some(address(0x1c8))
                })
        }));
    }
}

#[test]
fn unreachable_frame_setup_discovers_a_hypothesis_and_its_original_call_graph() {
    let mut code = vec![0xc3];
    code.resize(0x10, 0xcc);
    code.extend_from_slice(&[0x55, 0x8b, 0xec, 0xe8, 0x18, 0, 0, 0, 0x5d, 0xc3]);
    code.resize(0x30, 0xcc);
    code.push(0xc3);
    let analysis = run(&code, &[], ResourceBounds::default()).unwrap();
    assert_eq!(
        analysis
            .functions
            .iter()
            .map(|function| function.entry)
            .collect::<Vec<_>>(),
        [address(0), address(0x10), address(0x30)]
    );
    let discovered = &analysis.functions[1];
    assert!(
        discovered
            .evidence
            .iter()
            .any(|evidence| evidence.origin == SeedOrigin::ProloguePattern
                && evidence.source == Some(address(0x10)))
    );
    let graph = analysis.call_graph.as_ref().unwrap();
    assert_eq!(graph.edges.len(), 1);
    assert_eq!(graph.edges[0].caller, address(0x10));
    assert_eq!(graph.edges[0].callee, Some(address(0x30)));
    assert_eq!(graph.edges[0].transfer.source, address(0x13));
    support::assert_native_report_round_trip(&analysis).unwrap();
}

#[test]
fn hotpatch_and_enter_patterns_do_not_create_a_duplicate_push_entry() {
    let mut code = vec![0xc3];
    code.resize(0x10, 0xcc);
    code.extend_from_slice(&[0x8b, 0xff, 0x55, 0x89, 0xe5, 0x5d, 0xc3]);
    code.resize(0x20, 0xcc);
    code.extend_from_slice(&[0xc8, 0x10, 0, 0, 0xc9, 0xc3]);
    let analysis = run(&code, &[], ResourceBounds::default()).unwrap();
    assert_eq!(
        analysis
            .functions
            .iter()
            .map(|function| function.entry)
            .collect::<Vec<_>>(),
        [address(0), address(0x10), address(0x20)]
    );
    assert!(analysis.functions[1..].iter().all(|function| {
        function
            .evidence
            .iter()
            .any(|evidence| evidence.origin == SeedOrigin::ProloguePattern)
    }));
}

#[test]
fn enter_bytes_state_no_entry_without_a_boundary_or_a_routine() {
    for (offset, bytes, reason) in [
        // mov eax, 1; enter 16, 0; leave; ret
        (
            0x13,
            &[0xb8, 1, 0, 0, 0, 0xc8, 0x10, 0, 0, 0xc9, 0xc3][..],
            "follows code",
        ),
        (0x20, &[0xc8, 0x10, 0, 0, 0x0f, 0xff], "does not decode"),
        (0x20, &[0xc8, 0x10, 0, 0], "runs into filler"),
    ] {
        let mut code = vec![0xcc; 0x40];
        code[0] = 0xc3;
        code[offset..offset + bytes.len()].copy_from_slice(bytes);
        let analysis = run(&code, &[], ResourceBounds::default()).unwrap();
        assert_eq!(analysis.functions.len(), 1, "{reason}");
    }
}

#[test]
fn a_jump_through_an_import_inside_a_function_is_no_entry() {
    // test eax, eax; je 0xa; jmp [import]; ret
    let mut bytes = import_thunk_image();
    bytes[0x200..0x220].fill(0xcc);
    bytes[0x200..0x20b]
        .copy_from_slice(&[0x85, 0xc0, 0x74, 6, 0xff, 0x25, 0x50, 0x11, 0x40, 0, 0xc3]);
    let analysis = run_image(&bytes, &[], ResourceBounds::default(), &IcedDecoder, None).unwrap();
    assert!(
        analysis
            .functions
            .iter()
            .flat_map(|function| &function.evidence)
            .all(|evidence| evidence.origin != SeedOrigin::ImportThunk)
    );
}

#[test]
fn frame_bytes_inside_an_already_decoded_immediate_are_not_entry_hypotheses() {
    let analysis = run(
        &[0xb8, 0x55, 0x8b, 0xec, 0, 0xc3],
        &[],
        ResourceBounds::default(),
    )
    .unwrap();
    assert_eq!(analysis.functions.len(), 1);
    assert_eq!(analysis.functions[0].entry, address(0));
    assert!(
        analysis.functions[0]
            .evidence
            .iter()
            .all(|evidence| evidence.origin != SeedOrigin::ProloguePattern)
    );
}

#[test]
fn frame_bytes_inside_a_newly_discovered_body_are_not_second_entry_hypotheses() {
    let mut code = vec![0xc3];
    code.resize(0x10, 0xcc);
    code.extend_from_slice(&[0x55, 0x8b, 0xec, 0xb8, 0x55, 0x8b, 0xec, 0, 0x5d, 0xc3]);
    let analysis = run(&code, &[], ResourceBounds::default()).unwrap();
    assert_eq!(
        analysis
            .functions
            .iter()
            .map(|function| function.entry)
            .collect::<Vec<_>>(),
        [address(0), address(0x10)]
    );
    assert!(
        !analysis
            .references
            .iter()
            .any(|edge| edge.source == address(0x14))
    );
}

#[test]
fn explicit_overlapping_entries_survive_deferred_prologue_admission() {
    let mut code = vec![0xc3];
    code.resize(0x10, 0xcc);
    code.extend_from_slice(&[0x55, 0x8b, 0xec, 0xb8, 0x55, 0x8b, 0xec, 0, 0x5d, 0xc3]);
    let analysis = run(&code, &[address(0x14)], ResourceBounds::default()).unwrap();
    assert_eq!(
        analysis
            .functions
            .iter()
            .map(|function| function.entry)
            .collect::<Vec<_>>(),
        [address(0), address(0x10), address(0x14)]
    );
    assert!(
        analysis.functions[2]
            .evidence
            .iter()
            .any(|evidence| evidence.origin == SeedOrigin::User)
    );
}

#[test]
fn a_frame_at_a_reachable_branch_target_supplies_scoped_terminal_call_evidence() {
    let mut code = vec![0xe9, 0x0b, 0, 0, 0];
    code.resize(0x10, 0xcc);
    code.extend_from_slice(&[0x55, 0x8b, 0xec, 0x5d, 0xc3]);
    let analysis = run(&code, &[], ResourceBounds::default()).unwrap();
    assert_eq!(
        analysis
            .functions
            .iter()
            .map(|function| function.entry)
            .collect::<Vec<_>>(),
        [address(0), address(0x10)]
    );
    assert!(
        analysis
            .references
            .iter()
            .any(|edge| edge.source == address(0) && edge.kind == EdgeKind::Branch)
    );
    let graph = analysis.call_graph.as_ref().unwrap();
    assert_eq!(graph.edges.len(), 1);
    assert_eq!(graph.edges[0].caller, address(0));
    assert_eq!(graph.edges[0].callee, Some(address(0x10)));
    assert_eq!(graph.edges[0].transfer.kind, EdgeKind::TailCall);
}

#[test]
fn presentation_only_provider_never_fabricates_unreachable_prologue_evidence() {
    let mut code = vec![0xc3];
    code.resize(0x10, 0xcc);
    code.extend_from_slice(&[0x55, 0x8b, 0xec, 0x5d, 0xc3]);
    let analysis =
        run_with_decoder(&code, &[], ResourceBounds::default(), &YaxpeaxDecoder).unwrap();
    assert_eq!(analysis.functions.len(), 1);
    assert!(
        analysis.functions[0]
            .evidence
            .iter()
            .all(|evidence| evidence.origin != SeedOrigin::ProloguePattern)
    );
}

#[test]
fn frame_patterns_in_nonexecutable_sections_are_not_probed() {
    let mut bytes = small_image();
    bytes[0x19c..0x1a0].copy_from_slice(&0x4000_0040_u32.to_le_bytes());
    bytes[0x210..0x215].copy_from_slice(&[0x55, 0x8b, 0xec, 0x5d, 0xc3]);
    let analysis = run_image(&bytes, &[], ResourceBounds::default(), &IcedDecoder, None).unwrap();
    assert_eq!(analysis.functions.len(), 1);
    assert!(
        analysis.functions[0]
            .evidence
            .iter()
            .all(|evidence| evidence.origin != SeedOrigin::ProloguePattern)
    );
}

#[test]
fn a_known_non_returning_call_keeps_its_target_and_loses_only_its_continuation() {
    let bytes = import_thunk_image();
    let known = BTreeSet::from([address(0x10)]);
    let analysis = run_image(
        &bytes,
        &[],
        ResourceBounds::default(),
        &IcedDecoder,
        Some(&known),
    )
    .unwrap();
    assert_eq!(analysis.function_property_reads, vec![address(0x10)]);
    assert!(
        analysis
            .references
            .iter()
            .any(|edge| edge.source == address(0)
                && edge.target == Some(address(0x10))
                && edge.kind == EdgeKind::Call)
    );
    assert!(
        !analysis
            .references
            .iter()
            .any(|edge| edge.source == address(0) && edge.kind == EdgeKind::Fallthrough)
    );
    assert!(
        !analysis
            .references
            .iter()
            .any(|edge| edge.source == address(5))
    );
    let caller = analysis
        .functions
        .iter()
        .find(|function| function.entry == address(0))
        .unwrap();
    assert_eq!(caller.blocks.len(), 1);
    assert_eq!(caller.blocks[0].end_exclusive, address(5));
    assert!(
        caller.blocks[0]
            .successors
            .iter()
            .all(|edge| edge.kind != EdgeKind::Fallthrough)
    );
    assert!(
        analysis
            .functions
            .iter()
            .any(|function| function.entry == address(0x10) && function.thunk.is_some())
    );
    assert!(
        analysis
            .references
            .iter()
            .any(|edge| edge.source == address(0x18) && edge.kind == EdgeKind::IndirectJump)
    );
}

#[test]
fn absent_or_unrelated_return_facts_restore_the_identical_original_graph() {
    let bytes = import_thunk_image();
    let baseline = run_image(&bytes, &[], ResourceBounds::default(), &IcedDecoder, None).unwrap();
    let unrelated = BTreeSet::from([address(0x20)]);
    let unchanged = run_image(
        &bytes,
        &[],
        ResourceBounds::default(),
        &IcedDecoder,
        Some(&unrelated),
    )
    .unwrap();
    assert_eq!(format!("{baseline:?}"), format!("{unchanged:?}"));
    assert_eq!(baseline.function_property_reads, vec![address(0x10)]);
    assert!(
        baseline
            .references
            .iter()
            .any(|edge| edge.source == address(0)
                && edge.target == Some(address(5))
                && edge.kind == EdgeKind::Fallthrough)
    );
    let known = BTreeSet::from([address(0x10)]);
    let stopped = run_image(
        &bytes,
        &[],
        ResourceBounds::default(),
        &IcedDecoder,
        Some(&known),
    )
    .unwrap();
    assert_ne!(stopped.references, baseline.references);
    let restored = run_image(&bytes, &[], ResourceBounds::default(), &IcedDecoder, None).unwrap();
    assert_eq!(format!("{baseline:?}"), format!("{restored:?}"));
}

#[test]
fn an_independent_seed_after_a_non_returning_call_preserves_its_own_body() {
    let bytes = import_thunk_image();
    let known = BTreeSet::from([address(0x10)]);
    let analysis = run_image(
        &bytes,
        &[address(5)],
        ResourceBounds::default(),
        &IcedDecoder,
        Some(&known),
    )
    .unwrap();
    let continuation = analysis
        .functions
        .iter()
        .find(|function| function.entry == address(5))
        .unwrap();
    assert!(
        continuation
            .evidence
            .iter()
            .any(|evidence| evidence.origin == SeedOrigin::User)
    );
    assert!(
        analysis
            .references
            .iter()
            .any(|edge| edge.source == address(5) && edge.kind == EdgeKind::IndirectCall)
    );
    assert!(
        !analysis
            .references
            .iter()
            .any(|edge| edge.source == address(0) && edge.kind == EdgeKind::Fallthrough)
    );
    let caller = analysis
        .functions
        .iter()
        .find(|function| function.entry == address(0))
        .unwrap();
    assert_eq!(caller.blocks.len(), 1);
}

#[test]
fn a_branch_join_after_a_non_returning_call_remains_reachable() {
    let mut bytes = import_thunk_image();
    bytes[0x200..0x20e].copy_from_slice(&[
        0x75, 5, 0xe8, 9, 0, 0, 0, 0xff, 0x15, 0x54, 0x11, 0x40, 0, 0xc3,
    ]);
    let known = BTreeSet::from([address(0x10)]);
    let analysis = run_image(
        &bytes,
        &[],
        ResourceBounds::default(),
        &IcedDecoder,
        Some(&known),
    )
    .unwrap();
    assert!(
        analysis
            .references
            .iter()
            .any(|edge| edge.source == address(0)
                && edge.target == Some(address(7))
                && edge.kind == EdgeKind::Branch)
    );
    assert!(
        analysis
            .references
            .iter()
            .any(|edge| edge.source == address(2)
                && edge.target == Some(address(0x10))
                && edge.kind == EdgeKind::Call)
    );
    assert!(
        !analysis
            .references
            .iter()
            .any(|edge| edge.source == address(2) && edge.kind == EdgeKind::Fallthrough)
    );
    assert!(
        analysis
            .references
            .iter()
            .any(|edge| edge.source == address(7) && edge.kind == EdgeKind::IndirectCall)
    );
    let caller = analysis
        .functions
        .iter()
        .find(|function| function.entry == address(0))
        .unwrap();
    assert!(caller.blocks.iter().any(|block| block.start == address(7)));
    assert!(
        caller
            .blocks
            .iter()
            .find(|block| block.start == address(2))
            .unwrap()
            .successors
            .iter()
            .all(|edge| edge.kind != EdgeKind::Fallthrough)
    );
}

fn run(
    code: &[u8],
    entries: &[VirtualAddress],
    bounds: ResourceBounds,
) -> Result<StaticAnalysis, PassStop> {
    run_with_decoder(code, entries, bounds, &IcedDecoder)
}

fn run_with_decoder(
    code: &[u8],
    entries: &[VirtualAddress],
    bounds: ResourceBounds,
    decoder: &dyn Decoder,
) -> Result<StaticAnalysis, PassStop> {
    let mut bytes = small_image();
    bytes[0x200..].fill(0xcc);
    bytes[0x200..0x200 + code.len()].copy_from_slice(code);
    run_image(&bytes, entries, bounds, decoder, None)
}

fn run_image(
    bytes: &[u8],
    entries: &[VirtualAddress],
    bounds: ResourceBounds,
    decoder: &dyn Decoder,
    no_return_functions: Option<&BTreeSet<VirtualAddress>>,
) -> Result<StaticAnalysis, PassStop> {
    let image = ObjectLoader
        .load(bytes, &ResourceBounds::default())
        .unwrap();
    let pass = RecursiveAnalysis::builder()
        .identity(PassIdentity::built_in("test-static").unwrap())
        .decoder(decoder)
        .image(&image)
        .bytes(bytes)
        .additional_entries(entries)
        .maybe_no_return_functions(
            no_return_functions.map(precision_static_analysis::NoReturnFunctions::from),
        )
        .build();
    let context = precision_fixtures::checked_pass_context(&bounds, pass.resource_declarations());
    pass.run_with_budget(&mut PassBudget::new(&context))
}

#[test]
fn calls_discover_entries_and_conditionals_split_both_successors() {
    let analysis = run(
        &[0xe8, 5, 0, 0, 0, 0x75, 1, 0xc3, 0xc3, 0xcc, 0xc3],
        &[],
        ResourceBounds::default(),
    )
    .unwrap();
    assert_eq!(analysis.functions.len(), 2);
    let caller = &analysis.functions[0];
    assert_eq!(caller.entry, address(0));
    assert_eq!(caller.blocks.len(), 4);
    assert_eq!(caller.blocks[0].end_exclusive, address(5));
    assert!(
        analysis
            .references
            .iter()
            .any(|edge| edge.source == address(0)
                && edge.target == Some(address(10))
                && edge.kind == EdgeKind::Call)
    );
    assert!(
        analysis.functions[1]
            .evidence
            .iter()
            .any(|seed| seed.origin == SeedOrigin::DirectCall && seed.source == Some(address(0)))
    );
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
}

#[test]
fn an_unconditional_branch_does_not_decode_the_data_gap() {
    let analysis = run(
        &[0xeb, 3, 0xcc, 0xcc, 0xcc, 0xc3],
        &[],
        ResourceBounds::default(),
    )
    .unwrap();
    let blocks = &analysis.functions[0].blocks;
    assert_eq!(blocks.len(), 2);
    assert_eq!(blocks[0].start, address(0));
    assert_eq!(blocks[1].start, address(5));
    assert!(
        analysis
            .references
            .iter()
            .all(|edge| edge.source != address(2))
    );
}

#[test]
fn a_self_loop_is_a_branch_and_not_a_tail_call() {
    let analysis = run(&[0xeb, 0xfe], &[], ResourceBounds::default()).unwrap();
    assert_eq!(analysis.functions.len(), 1);
    assert_eq!(analysis.functions[0].blocks.len(), 1);
    let edge = &analysis.functions[0].blocks[0].successors[0];
    assert_eq!(edge.kind, EdgeKind::Branch);
    assert_eq!(edge.target, Some(address(0)));
}

#[test]
fn a_jump_to_another_seed_is_a_tail_call_in_the_function_graph() {
    let analysis = run(
        &[0xeb, 1, 0xcc, 0xc3],
        &[address(3)],
        ResourceBounds::default(),
    )
    .unwrap();
    assert_eq!(analysis.functions.len(), 2);
    assert_eq!(analysis.functions[0].blocks.len(), 1);
    assert_eq!(
        analysis.functions[0].blocks[0].successors[0].kind,
        EdgeKind::TailCall
    );
}

#[test]
fn pointer_slots_do_not_become_indirect_targets() {
    let analysis = run(
        &[0xff, 0x15, 0x00, 0x20, 0x40, 0, 0xc3],
        &[],
        ResourceBounds::default(),
    )
    .unwrap();
    let edge = &analysis.references[0];
    assert_eq!(edge.kind, EdgeKind::IndirectCall);
    assert_eq!(edge.target, None);
    assert_eq!(edge.pointer_slot, Some(VirtualAddress::new(0x0040_2000)));
    assert_eq!(analysis.functions.len(), 1);
    assert!(analysis.diagnostics.is_empty());
}

#[test]
fn reachable_overlapping_decodings_are_preserved_and_diagnosed() {
    let analysis = run(&[0x75, 0xff, 0xc3], &[], ResourceBounds::default()).unwrap();
    assert!(
        analysis
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.address == address(1)
                && matches!(diagnostic.kind, AnalysisDiagnosticKind::Overlap))
    );
}

#[test]
fn explicit_entries_are_deduplicated_and_keep_their_evidence() {
    let analysis = run(
        &[0xc3],
        &[address(0), address(0)],
        ResourceBounds::default(),
    )
    .unwrap();
    assert_eq!(analysis.functions.len(), 1);
    assert_eq!(analysis.functions[0].evidence.len(), 2);
}

#[test]
fn a_call_outside_executable_bytes_is_not_a_discovered_function() {
    let analysis = run(
        &[0xe8, 0xfb, 0xef, 0x0f, 0, 0xc3],
        &[],
        ResourceBounds::default(),
    )
    .unwrap();
    assert_eq!(analysis.functions.len(), 1);
    assert!(
        analysis
            .diagnostics
            .iter()
            .any(
                |diagnostic| diagnostic.address == VirtualAddress::new(0x0050_0000)
                    && matches!(diagnostic.kind, AnalysisDiagnosticKind::Unmapped)
            )
    );
}

#[test]
fn resource_bounds_stop_work_before_a_result_is_returned() {
    for bounds in [
        ResourceBounds::builder().entry_count(0).build(),
        ResourceBounds::builder().queue_length(0).build(),
        ResourceBounds::builder().pass_memory_bytes(0).build(),
    ] {
        assert!(matches!(run(&[0xc3], &[], bounds), Err(PassStop::Bound(_))));
    }
}

#[test]
fn an_expired_deadline_stops_even_a_small_graph() {
    let bounds = ResourceBounds::builder().pass_time_budget_ms(0).build();
    assert_eq!(bounds.pass_time_budget(), Duration::ZERO);
    assert!(matches!(
        run(&[0xc3], &[], bounds),
        Err(PassStop::DeadlineReached)
    ));
}

#[test]
fn address_evidence_recovers_referenced_ascii_and_unicode_strings() {
    let mut code = vec![0xcc; 192];
    code[..5].copy_from_slice(&[0x68, 0x40, 0x10, 0x40, 0]);
    code[5..10].copy_from_slice(&[0xa1, 0x80, 0x10, 0x40, 0]);
    code[10] = 0xc3;
    code[64..70].copy_from_slice(b"hello\0");
    let unicode: Vec<_> = "世界\u{1f642}例"
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    code[128..128 + unicode.len()].copy_from_slice(&unicode);
    let analysis = run(&code, &[], ResourceBounds::default()).unwrap();
    assert_eq!(analysis.data_references.len(), 2);
    support::assert_native_report_round_trip(&analysis).unwrap();
    assert!(
        analysis
            .strings
            .iter()
            .any(|candidate| candidate.address == address(64) && candidate.text == "hello")
    );
    assert!(
        analysis
            .strings
            .iter()
            .any(|candidate| candidate.address == address(128)
                && candidate.text == "世界\u{1f642}例")
    );
}

#[test]
fn shared_tails_remain_in_each_function_hypothesis() {
    let analysis = run(
        &[0xeb, 4, 0xcc, 0xeb, 1, 0xcc, 0xc3],
        &[address(3)],
        ResourceBounds::default(),
    )
    .unwrap();
    assert_eq!(analysis.functions.len(), 2);
    for function in &analysis.functions {
        assert_eq!(function.blocks.len(), 2);
        assert_eq!(function.blocks[1].start, address(6));
        assert_eq!(function.blocks[1].end_exclusive, address(7));
    }
}

#[test]
fn a_declared_entry_without_execute_permission_is_followed_and_diagnosed() {
    let mut bytes = small_image();
    bytes[0x19c..0x1a0].copy_from_slice(&0xc000_0040_u32.to_le_bytes());
    let analysis = run_image(&bytes, &[], ResourceBounds::default(), &IcedDecoder, None).unwrap();
    assert_eq!(analysis.functions.len(), 1);
    assert_eq!(analysis.functions[0].blocks[0].end_exclusive, address(5));
    assert_eq!(
        analysis.functions[0].blocks[0].successors[0].kind,
        EdgeKind::Return
    );
    assert!(
        analysis
            .diagnostics
            .iter()
            .all(|diagnostic| matches!(diagnostic.kind, AnalysisDiagnosticKind::NonExecutable))
    );
    assert_eq!(analysis.diagnostics.len(), 4);
}

#[test]
fn duplicate_branch_successors_fit_one_queue_slot() {
    let bounds = ResourceBounds::builder().queue_length(1).build();
    let analysis = run(&[0x75, 0, 0xc3], &[], bounds).unwrap();
    assert_eq!(analysis.functions[0].blocks.len(), 2);
}

#[test]
fn a_presentation_only_decoder_keeps_its_missing_semantics_explicit() {
    let analysis = run_with_decoder(
        &[0x90, 0xc3],
        &[],
        ResourceBounds::default(),
        &YaxpeaxDecoder,
    )
    .unwrap();
    assert_eq!(analysis.diagnostics.len(), 1);
    assert!(matches!(
        analysis.diagnostics[0].kind,
        AnalysisDiagnosticKind::MissingSemantics
    ));
    assert_eq!(analysis.functions[0].blocks[0].end_exclusive, address(1));
    assert_eq!(analysis.references[0].kind, EdgeKind::Unknown);
}

#[test]
fn invalid_and_truncated_instructions_stop_only_their_path() {
    let mut truncated = vec![0xcc; 0x200];
    truncated[0x1ff] = 0xe8;
    for (code, entries, failed, expected) in [
        (&[0xf0, 0x90][..], vec![], address(0), DecodeError::Invalid),
        (
            truncated.as_slice(),
            vec![address(0x1ff)],
            address(0x1ff),
            DecodeError::Truncated,
        ),
    ] {
        let analysis = run(code, &entries, ResourceBounds::default()).unwrap();
        assert!(analysis.diagnostics.iter().any(|diagnostic| {
            diagnostic.address == failed
                && matches!(diagnostic.kind, AnalysisDiagnosticKind::Decode(error) if error == expected)
        }));
    }
}

#[test]
fn seed_order_and_repetition_do_not_change_graph_order_or_evidence() {
    let code = [0xe8, 5, 0, 0, 0, 0x75, 1, 0xc3, 0xc3, 0xcc, 0xc3];
    let first = run(&code, &[address(10), address(8)], ResourceBounds::default()).unwrap();
    let second = run(
        &code,
        &[address(8), address(10), address(8)],
        ResourceBounds::default(),
    )
    .unwrap();
    assert_eq!(format!("{first:?}"), format!("{second:?}"));
}
