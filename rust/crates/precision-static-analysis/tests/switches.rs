//! Bounded indexed dispatch from typed instructions and file-backed table slots.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "synthetic fixture assertions"
)]

#[path = "support/entries.rs"]
mod entries;

use entries::stated_entries;
use precision_binary_model::VirtualAddress;
use precision_decoder::X86Register32;
use precision_decoder_iced_x86::IcedDecoder;
use precision_fixtures::{SMALL_IMAGE_TEXT_ADDRESS, switch_image};
use precision_loader::Loader;
use precision_loader_object::ObjectLoader;
use precision_pass_host::{Pass, PassBudget, PassIdentity, PassStop};
use precision_resource_bounds::ResourceBounds;
use precision_static_analysis::{EdgeKind, IndexBound, RecursiveAnalysis, StaticAnalysis};

fn address(offset: u64) -> VirtualAddress {
    VirtualAddress::new(SMALL_IMAGE_TEXT_ADDRESS + offset)
}

fn run(
    bytes: &[u8],
    entries: &[VirtualAddress],
    bounds: ResourceBounds,
) -> Result<StaticAnalysis, PassStop> {
    let image = ObjectLoader
        .load(bytes, &ResourceBounds::default())
        .unwrap();
    let pass = RecursiveAnalysis::builder()
        .identity(PassIdentity::built_in("switch-test").unwrap())
        .decoder(&IcedDecoder)
        .image(&image)
        .bytes(bytes)
        .additional_entries(entries)
        .build();
    let context = precision_fixtures::checked_pass_context(&bounds, pass.resource_declarations());
    pass.run_with_budget(&mut PassBudget::new(&context))
}

#[test]
fn guarded_slots_discover_cases_and_case_only_calls_without_erasing_the_indirect_edge() {
    let analysis = run(&switch_image(), &[], ResourceBounds::default()).unwrap();
    assert_eq!(analysis.jump_tables.len(), 1);
    let table = &analysis.jump_tables[0];
    assert_eq!(table.dispatch, address(5));
    assert_eq!(
        table.bound,
        IndexBound::Guard {
            comparison: address(0),
            guard: address(3),
            default_target: address(0x40),
        }
    );
    assert_eq!(table.index_register, X86Register32::Eax);
    assert_eq!(
        table
            .entries
            .iter()
            .map(|entry| (entry.index, entry.slot, entry.target))
            .collect::<Vec<_>>(),
        vec![
            (0, address(0x80), address(0x20)),
            (1, address(0x84), address(0x30)),
            (2, address(0x88), address(0x20))
        ]
    );
    assert!(
        analysis
            .functions
            .iter()
            .any(|function| function.entry == address(0x50))
    );
    let function = analysis
        .functions
        .iter()
        .find(|function| function.entry == address(0))
        .unwrap();
    assert!(
        function
            .blocks
            .iter()
            .any(|block| block.start == address(0x20))
    );
    assert!(
        function
            .blocks
            .iter()
            .any(|block| block.start == address(0x30))
    );
    let edges: Vec<_> = analysis
        .references
        .iter()
        .filter(|edge| edge.source == address(5))
        .collect();
    assert_eq!(edges.len(), 3);
    assert_eq!(edges[0].kind, EdgeKind::IndirectJump);
    assert_eq!(edges[0].target, None);
    assert_eq!(
        edges
            .iter()
            .filter(|edge| edge.kind == EdgeKind::SwitchCase)
            .map(|edge| edge.target)
            .collect::<Vec<_>>(),
        vec![Some(address(0x20)), Some(address(0x30))]
    );
}

#[test]
fn above_or_equal_excludes_the_bound_and_signed_guards_are_not_unsigned_bounds() {
    let mut bytes = switch_image();
    bytes[0x203] = 0x73;
    assert_eq!(
        run(&bytes, &[], ResourceBounds::default())
            .unwrap()
            .jump_tables[0]
            .entries
            .len(),
        2
    );
    bytes[0x203] = 0x7f;
    assert_eq!(
        run(&bytes, &[], ResourceBounds::default())
            .unwrap()
            .jump_tables,
        vec![]
    );
}

#[test]
fn index_mismatches_and_entry_points_bypassing_the_guard_remain_unresolved() {
    let mut bytes = switch_image();
    bytes[0x207] = 0x8d;
    assert_eq!(
        run(&bytes, &[], ResourceBounds::default())
            .unwrap()
            .jump_tables,
        vec![]
    );
    for offset in [3, 5] {
        let analysis = run(
            &switch_image(),
            &[address(offset)],
            ResourceBounds::default(),
        )
        .unwrap();
        assert_eq!(analysis.jump_tables, vec![]);
        assert!(!stated_entries(&analysis).contains(&address(0x50)));
    }
}

#[test]
fn a_known_branch_into_dispatch_invalidates_the_bounds_evidence() {
    let mut bytes = switch_image();
    bytes[0x240..0x242].copy_from_slice(&[0xeb, 0xc3]);
    assert_eq!(
        run(&bytes, &[], ResourceBounds::default())
            .unwrap()
            .jump_tables,
        vec![]
    );
}

#[test]
fn truncated_tables_do_not_guess_the_missing_slots_or_decode_table_bytes() {
    let mut bytes = switch_image();
    bytes[0x208..0x20c].copy_from_slice(
        &u32::try_from(SMALL_IMAGE_TEXT_ADDRESS + 0x1fc)
            .unwrap()
            .to_le_bytes(),
    );
    let analysis = run(&bytes, &[], ResourceBounds::default()).unwrap();
    assert_eq!(analysis.jump_tables, vec![]);
    assert_eq!(stated_entries(&analysis).len(), 1);
}

#[test]
fn a_discovered_bypass_retracts_table_only_function_discovery() {
    let mut bytes = switch_image();
    bytes[0x250..0x252].copy_from_slice(&[0xeb, 0xb3]);
    let analysis = run(&bytes, &[], ResourceBounds::default()).unwrap();
    assert_eq!(analysis.jump_tables, vec![]);
    assert_eq!(stated_entries(&analysis).len(), 1);
    assert!(
        !analysis
            .references
            .iter()
            .any(|edge| edge.source == address(0x20))
    );
}

#[test]
fn an_address_copied_by_a_retracted_case_states_no_function() {
    // Case 0x23: push 0x401073; mov eax, ecx; jmp 5, which enters the dispatch without a bound.
    let mut bytes = switch_image();
    bytes[0x220..0x240].fill(0xcc);
    bytes[0x223] = 0x68;
    bytes[0x224..0x228].copy_from_slice(&0x0040_1073_u32.to_le_bytes());
    bytes[0x228..0x22c].copy_from_slice(&[0x8b, 0xc1, 0xeb, 0xd9]);
    bytes[0x273..0x278].copy_from_slice(&[0x8b, 0x44, 0x24, 0x04, 0xc3]);
    for slot in 0..3 {
        bytes[0x280 + slot * 4..0x284 + slot * 4].copy_from_slice(&0x0040_1023_u32.to_le_bytes());
    }
    let analysis = run(&bytes, &[], ResourceBounds::default()).unwrap();
    assert_eq!(analysis.jump_tables, vec![]);
    assert!(!stated_entries(&analysis).contains(&address(0x73)));
    // When the case returns, the table and what the case states remain.
    bytes[0x228..0x22c].copy_from_slice(&[0xc3, 0xcc, 0xcc, 0xcc]);
    let analysis = run(&bytes, &[], ResourceBounds::default()).unwrap();
    assert_eq!(analysis.jump_tables.len(), 1);
    assert!(stated_entries(&analysis).contains(&address(0x73)));
}

#[test]
fn switch_processing_is_deterministic_and_obeys_pass_bounds() {
    let bytes = switch_image();
    let first = run(&bytes, &[], ResourceBounds::default()).unwrap();
    let second = run(&bytes, &[], ResourceBounds::default()).unwrap();
    assert_eq!(first.jump_tables, second.jump_tables);
    for bounds in [
        ResourceBounds::builder().entry_count(1).build(),
        ResourceBounds::builder().pass_memory_bytes(0).build(),
        ResourceBounds::builder().pass_time_budget_ms(0).build(),
    ] {
        assert!(run(&bytes, &[], bounds).is_err());
    }
}

#[test]
fn case_only_nested_tables_are_discovered_until_no_new_target_remains() {
    let mut bytes = switch_image();
    bytes[0x230..0x238].copy_from_slice(&[0x83, 0xf9, 1, 0x77, 0x0b, 0xff, 0x24, 0x8d]);
    bytes[0x238..0x23c].copy_from_slice(
        &u32::try_from(SMALL_IMAGE_TEXT_ADDRESS + 0x90)
            .unwrap()
            .to_le_bytes(),
    );
    for (index, offset) in [0x60, 0x70].into_iter().enumerate() {
        bytes[0x290 + index * 4..0x294 + index * 4].copy_from_slice(
            &u32::try_from(SMALL_IMAGE_TEXT_ADDRESS + offset)
                .unwrap()
                .to_le_bytes(),
        );
        bytes[0x200 + usize::try_from(offset).unwrap()] = 0xc3;
    }
    let analysis = run(&bytes, &[], ResourceBounds::default()).unwrap();
    assert_eq!(analysis.jump_tables.len(), 2);
    assert_eq!(analysis.jump_tables[1].dispatch, address(0x35));
    let blocks = &analysis.functions[0].blocks;
    assert!(blocks.iter().any(|block| block.start == address(0x60)));
    assert!(blocks.iter().any(|block| block.start == address(0x70)));
}

#[test]
fn a_slot_without_code_ends_the_table_and_starts_no_function() {
    let mut bytes = switch_image();
    bytes[0x284..0x288].copy_from_slice(&0xdead_beef_u32.to_le_bytes());
    let analysis = run(&bytes, &[], ResourceBounds::default()).unwrap();
    let targets: Vec<_> = analysis.jump_tables[0]
        .entries
        .iter()
        .map(|entry| entry.target)
        .collect();
    assert_eq!(targets, [address(0x20)]);
    let beyond = VirtualAddress::new(0xdead_beef);
    assert!(
        analysis
            .functions
            .iter()
            .all(|function| function.entry != beyond)
    );
}

#[test]
fn a_table_slot_into_its_own_dispatch_does_not_establish_a_bounded_index() {
    let mut bytes = switch_image();
    bytes[0x284..0x288].copy_from_slice(
        &u32::try_from(SMALL_IMAGE_TEXT_ADDRESS + 5)
            .unwrap()
            .to_le_bytes(),
    );
    assert_eq!(
        run(&bytes, &[], ResourceBounds::default())
            .unwrap()
            .jump_tables,
        vec![]
    );
}

#[test]
fn negative_extended_bounds_and_empty_ranges_do_not_allocate_a_guessed_table() {
    let mut bytes = switch_image();
    bytes[0x202] = 0xff;
    assert_eq!(
        run(&bytes, &[], ResourceBounds::default())
            .unwrap()
            .jump_tables,
        vec![]
    );
    bytes[0x202] = 0;
    bytes[0x203] = 0x73;
    assert_eq!(
        run(&bytes, &[], ResourceBounds::default())
            .unwrap()
            .jump_tables,
        vec![]
    );
}
