//! Paths from the bound of an index to its indexed jump, as compilers schedule them.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "synthetic fixture assertions"
)]

use precision_binary_model::VirtualAddress;
use precision_decoder::X86Register32;
use precision_decoder_iced_x86::IcedDecoder;
use precision_fixtures::{SMALL_IMAGE_TEXT_ADDRESS, switch_image};
use precision_loader::Loader;
use precision_loader_object::ObjectLoader;
use precision_pass_host::{Pass, PassIdentity};
use precision_resource_bounds::ResourceBounds;
use precision_static_analysis::{IndexBound, JumpTable, RecursiveAnalysis};

/// File offset of the first byte of code.
const CODE: usize = 0x200;
/// Code offset of the address table: three slots, to the cases at 0x20, 0x30 and 0x20.
const TABLE: u8 = 0x80;
/// Code offset of a table of bytes.
const INDEX_TABLE: u8 = 0xa0;

fn address(offset: u64) -> VirtualAddress {
    VirtualAddress::new(SMALL_IMAGE_TEXT_ADDRESS + offset)
}

/// `jmp dword ptr [index * 4 + table]`, with the index register in the bits of the scaled index byte.
fn dispatch(index: u8, table: u8) -> [u8; 7] {
    [0xff, 0x24, 0x85 | (index << 3), table, 0x10, 0x40, 0]
}

/// Tables recovered when the entry point holds the concatenated `parts`.
fn tables_with(parts: &[&[u8]], more: &[(usize, &[u8])]) -> Vec<JumpTable> {
    let mut bytes = switch_image();
    let code = parts.concat();
    assert!(code.len() <= 0x20, "the code ends before the first case");
    bytes[CODE..CODE + 0x20].fill(0xcc);
    bytes[CODE..CODE + code.len()].copy_from_slice(&code);
    for (offset, content) in more {
        bytes[CODE + offset..CODE + offset + content.len()].copy_from_slice(content);
    }
    let image = ObjectLoader
        .load(&bytes, &ResourceBounds::default())
        .unwrap();
    let pass = RecursiveAnalysis::builder()
        .identity(PassIdentity::built_in("index-bound-test").unwrap())
        .decoder(&IcedDecoder)
        .image(&image)
        .bytes(&bytes)
        .build();
    let context = precision_fixtures::checked_pass_context(
        &ResourceBounds::default(),
        pass.resource_declarations(),
    );
    pass.run(&context)
        .unwrap()
        .continue_value()
        .unwrap()
        .jump_tables
}

fn guard(comparison: u64, guard: u64, default_target: u64) -> IndexBound {
    IndexBound::Guard {
        comparison: address(comparison),
        guard: address(guard),
        default_target: address(default_target),
    }
}

fn indexes_and_targets(table: &JumpTable) -> Vec<(u32, u64)> {
    table
        .entries
        .iter()
        .map(|entry| (entry.index, entry.target.get() - SMALL_IMAGE_TEXT_ADDRESS))
        .collect()
}

#[test]
fn instructions_that_keep_the_index_and_the_flags_are_crossed() {
    // cmp eax, 2; push esi; mov esi, ecx; ja 0x40; push edi; jmp [eax*4 + table]
    let tables = tables_with(
        &[
            &[0x83, 0xf8, 2, 0x56, 0x8b, 0xf1, 0x77, 0x38, 0x57],
            &dispatch(0, TABLE),
        ],
        &[],
    );
    assert_eq!(tables.len(), 1);
    assert_eq!(tables[0].bound, guard(0, 6, 0x40));
    assert_eq!(tables[0].dispatch, address(9));
    assert_eq!(
        indexes_and_targets(&tables[0]),
        [(0, 0x20), (1, 0x30), (2, 0x20)]
    );
}

#[test]
fn a_written_index_or_written_flags_end_the_evidence() {
    for between in [
        &[0x83, 0xf8, 2, 0x8b, 0xc1, 0x77, 0x39, 0x90][..],
        &[0x83, 0xf8, 2, 0x77, 0x3b, 0x8b, 0x01, 0x90],
        &[0x83, 0xf8, 2, 0x85, 0xc9, 0x77, 0x39, 0x90],
        &[0x83, 0xf8, 2, 0x77, 0x3b, 0x8a, 0xc1, 0x90],
    ] {
        assert_eq!(
            tables_with(&[between, &dispatch(0, TABLE)], &[]),
            vec![],
            "{between:02x?}"
        );
    }
}

#[test]
fn a_copy_of_the_compared_register_is_the_same_index() {
    // cmp ecx, 2; ja 0x40; mov eax, ecx; jmp [eax*4 + table]
    let tables = tables_with(
        &[
            &[0x83, 0xf9, 2, 0x77, 0x3b, 0x8b, 0xc1],
            &dispatch(0, TABLE),
        ],
        &[],
    );
    assert_eq!(tables.len(), 1);
    assert_eq!(tables[0].index_register, X86Register32::Ecx);
    assert_eq!(tables[0].bound, guard(0, 3, 0x40));
}

#[test]
fn the_taken_edge_of_the_inverse_guard_bounds_the_index() {
    // cmp eax, 2; jbe 8; jmp 0x40; ... 8: jmp [eax*4 + table]
    let tables = tables_with(
        &[
            &[0x83, 0xf8, 2, 0x76, 3, 0xeb, 0x39, 0xcc],
            &dispatch(0, TABLE),
        ],
        &[],
    );
    assert_eq!(tables.len(), 1);
    assert_eq!(tables[0].bound, guard(0, 3, 5));
    assert_eq!(tables[0].entries.len(), 3);
}

#[test]
fn a_table_of_bytes_gives_the_slot_of_each_value() {
    // cmp eax, 3; ja 0x40; movzx ecx, byte ptr [eax + index table]; jmp [ecx*4 + table]
    let tables = tables_with(
        &[
            &[0x83, 0xf8, 3, 0x77, 0x3b],
            &[0x0f, 0xb6, 0x88, INDEX_TABLE, 0x10, 0x40, 0],
            &dispatch(1, TABLE),
        ],
        &[(usize::from(INDEX_TABLE), &[1, 1, 0, 2])],
    );
    assert_eq!(tables.len(), 1);
    let table = &tables[0];
    assert_eq!(table.index_register, X86Register32::Eax);
    assert_eq!(table.index_table, Some(address(u64::from(INDEX_TABLE))));
    assert_eq!(
        indexes_and_targets(table),
        [(0, 0x30), (1, 0x30), (2, 0x20), (3, 0x20)]
    );
    assert_eq!(table.entries[3].slot, address(u64::from(TABLE) + 8));
}

#[test]
fn a_table_of_bytes_without_a_bound_stays_unresolved() {
    // movzx ecx, byte ptr [eax + index table]; jmp [ecx*4 + table]
    assert_eq!(
        tables_with(
            &[
                &[0x0f, 0xb6, 0x88, INDEX_TABLE, 0x10, 0x40, 0],
                &dispatch(1, TABLE),
            ],
            &[],
        ),
        vec![]
    );
}

#[test]
fn a_mask_bounds_the_index_and_a_slot_inside_an_instruction_is_code() {
    // and eax, 3; jmp [eax*4 + the displacement of this jump]
    let masked = [0x83, 0xe0, 3];
    let first_slot = 6;
    let tables = tables_with(
        &[&masked, &dispatch(0, first_slot)],
        &[
            (10, &0x0040_1030_u32.to_le_bytes()),
            (14, &0x0040_1020_u32.to_le_bytes()),
            (18, &0x0040_1030_u32.to_le_bytes()),
        ],
    );
    assert_eq!(tables.len(), 1);
    assert_eq!(
        tables[0].bound,
        IndexBound::Mask {
            instruction: address(0)
        }
    );
    assert_eq!(
        indexes_and_targets(&tables[0]),
        [(1, 0x30), (2, 0x20), (3, 0x30)]
    );
}

#[test]
fn every_joined_path_needs_its_bound_and_the_widest_one_is_kept() {
    // cmp ecx, 0; je 0x13; cmp eax, 1; ja 0x40; jmp 0x18; 0x13: cmp eax, 2; ja 0x40; 0x18: jmp [eax*4 + table]
    let both = [
        0x83, 0xf9, 0, 0x74, 0x0e, 0x83, 0xf8, 1, 0x77, 0x36, 0xeb, 0x0c, 0xcc, 0xcc, 0xcc, 0xcc,
        0xcc, 0xcc, 0xcc, 0x83, 0xf8, 2, 0x77, 0x28,
    ];
    let tables = tables_with(&[&both, &dispatch(0, TABLE)], &[]);
    assert_eq!(tables.len(), 1);
    assert_eq!(tables[0].bound, guard(0x13, 0x16, 0x40));
    let mut one = both;
    one[5..10].copy_from_slice(&[0x90; 5]);
    assert_eq!(tables_with(&[&one, &dispatch(0, TABLE)], &[]), vec![]);
}

#[test]
fn a_call_ends_the_evidence_of_a_register_it_may_write() {
    // cmp reg, 2; ja 0x40; call 0x50; jmp [reg*4 + table]
    let code = |register: u8| {
        tables_with(
            &[
                &[0x83, 0xf8 | register, 2, 0x77, 0x3b, 0xe8, 0x46, 0, 0, 0],
                &dispatch(register, TABLE),
            ],
            &[],
        )
    };
    assert_eq!(code(1), vec![]);
    let kept = code(6);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].index_register, X86Register32::Esi);
}

#[test]
fn a_register_holding_one_constant_bounds_like_the_constant() {
    // mov ecx, 2 (or push 2; pop ecx); cmp eax, ecx; ja 0x40; jmp [eax*4 + table]
    for constant in [
        &[0xb9, 2, 0, 0, 0, 0x90][..],
        &[0x6a, 2, 0x90, 0x59, 0x90, 0x90],
    ] {
        let tables = tables_with(
            &[constant, &[0x3b, 0xc1, 0x77, 0x36], &dispatch(0, TABLE)],
            &[],
        );
        assert_eq!(tables.len(), 1, "{constant:02x?}");
        assert_eq!(tables[0].bound, guard(6, 8, 0x40));
        assert_eq!(tables[0].entries.len(), 3);
    }
    // mov ecx, edx leaves an unknown value in place of the constant.
    assert_eq!(
        tables_with(
            &[
                &[0x8b, 0xca, 0x90, 0x90, 0x90, 0x90, 0x3b, 0xc1, 0x77, 0x36],
                &dispatch(0, TABLE)
            ],
            &[],
        ),
        vec![]
    );
}

#[test]
fn a_constant_index_joins_a_path_whose_bound_admits_it() {
    // test edx, edx; je 0xb; mov eax, N; jmp 0x10; 0xb: cmp eax, 2; ja 0x40; 0x10: jmp [eax*4 + table]
    let with_constant = |constant: u8| {
        tables_with(
            &[
                &[0x85, 0xd2, 0x74, 7, 0xb8, constant, 0, 0, 0, 0xeb, 5],
                &[0x83, 0xf8, 2, 0x77, 0x30],
                &dispatch(0, TABLE),
            ],
            &[],
        )
    };
    let tables = with_constant(1);
    assert_eq!(tables.len(), 1);
    assert_eq!(tables[0].bound, guard(0xb, 0xe, 0x40));
    assert_eq!(with_constant(3), vec![]);
}

#[test]
fn a_negated_index_reads_the_slots_downwards() {
    // cmp ecx, 2; ja 0x40; neg ecx; jmp [ecx*4 + last slot]
    let tables = tables_with(
        &[
            &[0x83, 0xf9, 2, 0x77, 0x3b, 0xf7, 0xd9],
            &dispatch(1, TABLE + 8),
        ],
        &[(usize::from(TABLE) + 8, &0x0040_1030_u32.to_le_bytes())],
    );
    assert_eq!(tables.len(), 1);
    assert_eq!(
        indexes_and_targets(&tables[0]),
        [(0, 0x30), (1, 0x30), (2, 0x20)]
    );
    assert_eq!(tables[0].entries[0].slot, address(u64::from(TABLE) + 8));
    assert_eq!(tables[0].entries[2].slot, address(u64::from(TABLE)));
}

#[test]
fn a_case_carries_the_bounds_that_hold_before_its_dispatch() {
    // and edx, 1; and eax, 1; jmp [eax*4 + table]; both cases: jmp [edx*4 + second table]
    let second = 0x90;
    let slots = [0x0040_1060_u32, 0x0040_1070]
        .map(u32::to_le_bytes)
        .concat();
    let tables = tables_with(
        &[&[0x83, 0xe2, 1, 0x83, 0xe0, 1], &dispatch(0, TABLE)],
        &[
            (0x20, &dispatch(2, second)),
            (0x30, &dispatch(2, second)),
            (usize::from(second), &slots),
            (0x60, &[0xc3]),
            (0x70, &[0xc3]),
        ],
    );
    let dispatches: Vec<_> = tables.iter().map(|table| table.dispatch).collect();
    assert_eq!(dispatches, [address(6), address(0x20), address(0x30)]);
    assert_eq!(
        tables[1].bound,
        IndexBound::Mask {
            instruction: address(0)
        }
    );
}

#[test]
fn a_nearer_comparison_of_a_part_of_the_index_leaves_the_switch_unresolved() {
    // cmp eax, 2; ja 0x40; cmp al, 1; ja 0x40; jmp [eax*4 + table]
    let part = [0x83, 0xf8, 2, 0x77, 0x3b, 0x3c, 1, 0x77, 0x37];
    // The same with cmp ax, 1.
    let half = [0x83, 0xf8, 2, 0x77, 0x3b, 0x66, 0x83, 0xf8, 1, 0x77, 0x35];
    for code in [&part[..], &half] {
        assert_eq!(
            tables_with(&[code, &dispatch(0, TABLE)], &[]),
            vec![],
            "{code:02x?}"
        );
    }
}

#[test]
fn a_part_of_a_register_or_a_value_in_memory_that_the_guard_compares_is_the_index() {
    for (code, register, reason) in [
        // cmp al, 2; ja 0x40; movzx edx, al; jmp [edx*4 + table]
        (
            &[0x3c, 2, 0x77, 0x3c, 0x0f, 0xb6, 0xd0][..],
            X86Register32::Eax,
            "a byte extended after the guard",
        ),
        // cmp dx, 2; ja 0x40; movzx edx, dx; jmp [edx*4 + table]
        (
            &[0x66, 0x83, 0xfa, 2, 0x77, 0x3a, 0x0f, 0xb7, 0xd2],
            X86Register32::Edx,
            "two bytes",
        ),
        // cmp eax, 2; ja 0x40; movzx edx, al; jmp [edx*4 + table]
        (
            &[0x83, 0xf8, 2, 0x77, 0x3b, 0x0f, 0xb6, 0xd0],
            X86Register32::Eax,
            "the byte of a register compared whole",
        ),
        // cmp dword [ecx + 4], 2; ja 0x40; mov edx, [ecx + 4]; jmp [edx*4 + table]
        (
            &[0x83, 0x79, 4, 2, 0x77, 0x3a, 0x8b, 0x51, 4],
            X86Register32::Edx,
            "a field",
        ),
        // cmp byte [ecx], 2; ja 0x40; movzx edx, byte [ecx]; jmp [edx*4 + table]
        (
            &[0x80, 0x39, 2, 0x77, 0x3b, 0x0f, 0xb6, 0x11],
            X86Register32::Edx,
            "a byte in memory",
        ),
        // cmp eax, 2; mov [ebp - 8], eax; ja 0x40; mov edx, [ebp - 8]; jmp [edx*4 + table]
        (
            &[
                0x83, 0xf8, 2, 0x89, 0x45, 0xf8, 0x77, 0x38, 0x8b, 0x55, 0xf8,
            ],
            X86Register32::Eax,
            "a value kept on the stack",
        ),
    ] {
        let tables = tables_with(&[code, &dispatch(2, TABLE)], &[]);
        assert_eq!(tables.len(), 1, "{reason}");
        assert_eq!(tables[0].index_register, register, "{reason}");
        assert_eq!(
            indexes_and_targets(&tables[0]),
            [(0, 0x20), (1, 0x30), (2, 0x20)],
            "{reason}"
        );
    }
}

#[test]
fn a_value_in_memory_that_may_change_after_the_guard_leaves_the_switch_unresolved() {
    for (code, reason) in [
        // cmp dword [ecx], 2; ja 0x40; mov [esi], eax; mov edx, [ecx]
        (
            &[0x83, 0x39, 2, 0x77, 0x3b, 0x89, 0x06, 0x8b, 0x11][..],
            "a store",
        ),
        // cmp dword [ecx], 2; ja 0x40; mov ecx, esi; mov edx, [ecx]
        (
            &[0x83, 0x39, 2, 0x77, 0x3b, 0x8b, 0xce, 0x8b, 0x11],
            "another base",
        ),
        // cmp byte [ecx], 2; ja 0x40; mov edx, [ecx]
        (
            &[0x80, 0x39, 2, 0x77, 0x3b, 0x8b, 0x11],
            "a byte of the index",
        ),
        // cmp dword [ecx + 4], 2; ja 0x40; mov edx, [ecx]
        (&[0x83, 0x79, 4, 2, 0x77, 0x3a, 0x8b, 0x11], "another field"),
    ] {
        assert_eq!(
            tables_with(&[code, &dispatch(2, TABLE)], &[]),
            vec![],
            "{reason}"
        );
    }
}

#[test]
fn a_nearer_signed_guard_leaves_the_switch_unresolved() {
    // cmp eax, 2; ja 0x40; cmp eax, 1; jg 0x40; jmp [eax*4 + table]
    let signed = [0x83, 0xf8, 2, 0x77, 0x3b, 0x83, 0xf8, 1, 0x7f, 0x36];
    assert_eq!(tables_with(&[&signed, &dispatch(0, TABLE)], &[]), vec![]);
}

#[test]
fn a_nearer_test_for_one_value_does_not_hide_the_bound() {
    // cmp eax, 2; ja 0x40; cmp al, 1; je 0x40; jmp [eax*4 + table]
    let equality = [0x83, 0xf8, 2, 0x77, 0x3b, 0x3c, 1, 0x74, 0x37];
    let tables = tables_with(&[&equality, &dispatch(0, TABLE)], &[]);
    assert_eq!(tables.len(), 1);
    assert_eq!(tables[0].entries.len(), 3);
}

#[test]
fn a_table_ends_at_a_slot_that_holds_no_code() {
    // cmp eax, 9; ja 0x40; jmp [eax*4 + table], with three slots before the filler
    let tables = tables_with(&[&[0x83, 0xf8, 9, 0x77, 0x3b], &dispatch(0, TABLE)], &[]);
    assert_eq!(tables.len(), 1);
    assert_eq!(tables[0].bound, guard(0, 3, 0x40));
    assert_eq!(
        indexes_and_targets(&tables[0]),
        [(0, 0x20), (1, 0x30), (2, 0x20)]
    );
}

#[test]
fn a_table_ends_where_the_table_of_another_jump_starts() {
    // 0: cmp eax, 2; ja 0x40; jmp [eax*4 + table]. 0x30: cmp eax, 0; ja 0x40; jmp [eax*4 + the third slot]
    let second = [&[0x83, 0xf8, 0, 0x77, 0x0b][..], &dispatch(0, TABLE + 8)].concat();
    let tables = tables_with(
        &[&[0x83, 0xf8, 2, 0x77, 0x3b], &dispatch(0, TABLE)],
        &[(0x30, &second)],
    );
    let found: Vec<_> = tables
        .iter()
        .map(|table| (table.dispatch, indexes_and_targets(table)))
        .collect();
    assert_eq!(
        found,
        [
            (address(5), vec![(0, 0x20), (1, 0x30)]),
            (address(0x35), vec![(0, 0x20)]),
        ]
    );
}

#[test]
fn a_push_can_replace_the_guarded_slot_under_a_frame_pointer() {
    // Save ECX and guard [ebp - 4]. Pop ECX and push EAX at the very same address.
    // Reading [ebp - 4] in EDX now gives an unchecked index.
    let guard = [0x55, 0x8b, 0xec, 0x51, 0x83, 0x7d, 0xfc, 2, 0x77, 0x36];
    let load = [0x8b, 0x55, 0xfc];
    assert_eq!(
        tables_with(&[&guard, &load, &dispatch(2, TABLE)], &[]).len(),
        1
    );
    assert_eq!(
        tables_with(&[&guard, &[0x59, 0x50], &load, &dispatch(2, TABLE)], &[]),
        []
    );
}
