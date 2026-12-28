//! Entries stated by addresses in data and in instructions, by jumps and by their place between functions.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "synthetic fixture assertions"
)]

use std::{collections::BTreeMap, sync::Mutex};

use precision_binary_model::VirtualAddress;
use precision_decoder::{
    DecodeError, DecodedInstruction, Decoder, FunctionPrologue, InstructionLength, TypedInstruction,
};
use precision_decoder_iced_x86::IcedDecoder;
use precision_fixtures::{DATA_ADDRESS, SMALL_IMAGE_TEXT_ADDRESS, code_and_data_image};
use precision_loader::Loader;
use precision_loader_object::ObjectLoader;
use precision_pass_host::{Pass, PassIdentity};
use precision_resource_bounds::{ResourceBound, ResourceBounds};
use precision_static_analysis::{
    AnalysisDiagnosticKind, RecursiveAnalysis, SeedOrigin, StaticAnalysis,
};

/// `mov eax, [esp + 4]; ret`, a routine that calls nothing.
const LEAF: [u8; 5] = [0x8b, 0x44, 0x24, 0x04, 0xc3];

/// The product decoder, counting the readings of each address by a check of a routine.
///
/// Such a check passes the rest of the section, where a look at what precedes an address passes one instruction.
#[derive(Debug, Default)]
struct CountingDecoder {
    readings: Mutex<BTreeMap<u64, usize>>,
}

impl Decoder for CountingDecoder {
    fn name(&self) -> &str {
        IcedDecoder.name()
    }

    fn probe_function_prologue(
        &self,
        bytes: &[u8],
        address: VirtualAddress,
    ) -> Option<FunctionPrologue> {
        IcedDecoder.probe_function_prologue(bytes, address)
    }

    fn decode_typed(
        &self,
        bytes: &[u8],
        address: VirtualAddress,
    ) -> Result<TypedInstruction, DecodeError> {
        if bytes.len() > usize::from(InstructionLength::longest().get()) {
            *self
                .readings
                .lock()
                .unwrap()
                .entry(address.get())
                .or_default() += 1;
        }
        IcedDecoder.decode_typed(bytes, address)
    }

    fn decode(
        &self,
        bytes: &[u8],
        address: VirtualAddress,
    ) -> Result<DecodedInstruction, DecodeError> {
        IcedDecoder.decode(bytes, address)
    }
}

/// Code that opens an exception frame for its caller.
///
/// push -1; push eax; mov eax, fs:[0]; push eax; mov eax, [esp + 0xc]; mov fs:[0], esp;
/// mov [esp + 0xc], ebp; lea ebp, [esp + 0xc]; push eax; ret
const FRAME_HELPER: [u8; 30] = [
    0x6a, 0xff, 0x50, 0x64, 0xa1, 0, 0, 0, 0, 0x50, 0x8b, 0x44, 0x24, 0x0c, 0x64, 0x89, 0x25, 0, 0,
    0, 0, 0x89, 0x6c, 0x24, 0x0c, 0x8d, 0x6c, 0x24, 0x0c, 0x50,
];

fn analyze(bytes: &[u8]) -> StaticAnalysis {
    analyze_with(bytes, &IcedDecoder)
}

fn analyze_with(bytes: &[u8], decoder: &dyn Decoder) -> StaticAnalysis {
    analyze_with_bounds(bytes, decoder, &ResourceBounds::default())
}

fn analyze_with_bounds(
    bytes: &[u8],
    decoder: &dyn Decoder,
    bounds: &ResourceBounds,
) -> StaticAnalysis {
    let image = ObjectLoader.load(bytes, bounds).unwrap();
    let pass = RecursiveAnalysis::builder()
        .identity(PassIdentity::built_in("code-address-test").unwrap())
        .decoder(decoder)
        .image(&image)
        .bytes(bytes)
        .build();
    let context = precision_fixtures::checked_pass_context(bounds, pass.resource_declarations());
    pass.run(&context).unwrap().continue_value().unwrap()
}

/// Code whose parts start at the given offsets, with breakpoint filler between them.
fn code(parts: &[(usize, &[u8])]) -> Vec<u8> {
    let mut code = vec![0xcc; 0x200];
    for (offset, part) in parts {
        code[*offset..*offset + part.len()].copy_from_slice(part);
    }
    code
}

fn words(values: &[u32]) -> Vec<u8> {
    values.iter().copied().flat_map(u32::to_le_bytes).collect()
}

/// Encoded address of the code at `offset`.
fn encoded(offset: u32) -> u32 {
    u32::try_from(SMALL_IMAGE_TEXT_ADDRESS).unwrap() + offset
}

/// Code offsets of the entries that evidence of `origin` supports, each with the source of that evidence.
fn entries(analysis: &StaticAnalysis, origin: SeedOrigin) -> Vec<(u64, Option<u64>)> {
    analysis
        .functions
        .iter()
        .flat_map(|function| {
            function
                .evidence
                .iter()
                .filter(|evidence| evidence.origin == origin)
                .map(|evidence| {
                    (
                        function.entry.get() - SMALL_IMAGE_TEXT_ADDRESS,
                        evidence.source.map(VirtualAddress::get),
                    )
                })
        })
        .collect()
}

fn stored(code: &[u8], data: &[u8]) -> Vec<(u64, Option<u64>)> {
    entries(
        &analyze(&code_and_data_image(code, data)),
        SeedOrigin::StoredAddress,
    )
}

#[test]
fn an_address_in_data_states_the_routine_it_points_to_and_keeps_each_slot() {
    let analysis = analyze(&code_and_data_image(
        &code(&[(0, &[0xc3]), (0x23, &LEAF)]),
        &words(&[7, encoded(0x23), encoded(0x23)]),
    ));
    assert_eq!(
        entries(&analysis, SeedOrigin::StoredAddress),
        [
            (0x23, Some(DATA_ADDRESS + 4)),
            (0x23, Some(DATA_ADDRESS + 8))
        ]
    );
}

#[test]
fn an_address_in_data_is_refused_where_no_function_can_start() {
    // 0x20: mov eax, [esp + 4]; ret, whose second byte also decodes; 0x30: nop; mov eax, [esp + 4]; ret.
    let code = code(&[
        (0, &[0xe8, 0x2b, 0, 0, 0, 0xc3]),
        (0x20, &LEAF),
        (0x30, &[0x40, 0x8b, 0x44, 0x24, 0x04, 0xc3]),
    ]);
    for offset in [0x21, 0x31, 0x32, 0x10] {
        assert_eq!(stored(&code, &words(&[encoded(offset)])), [], "{offset:x}");
    }
}

#[test]
fn a_stored_branch_target_is_checked_even_when_it_adds_no_work_to_the_queue() {
    // test eax, eax; je 8; xor eax, eax; ret; nop. At 8 the code can also stand alone.
    // The aligned target qualifies in the first search, the other in the last one.
    for (offset, displacement) in [(8_u32, 4), (16, 12)] {
        let mut bytes = vec![0x85, 0xc0, 0x74, displacement, 0x31, 0xc0, 0xc3];
        bytes.resize(usize::try_from(offset).unwrap(), 0x90);
        bytes.extend_from_slice(&LEAF);
        let data = words(&[encoded(offset)]);
        let analysis = analyze(&code_and_data_image(&bytes, &data));
        assert_eq!(entries(&analysis, SeedOrigin::StoredAddress), []);
        assert_eq!(analysis.functions.len(), 1);
        let target = VirtualAddress::new(u64::from(encoded(offset)));
        assert!(
            analysis.functions[0]
                .blocks
                .iter()
                .any(|block| block.start == target)
        );

        // Point the branch at its fallthrough. The data slot is independent evidence again.
        bytes[3] = 0;
        assert_eq!(
            stored(&bytes, &data),
            [(u64::from(offset), Some(DATA_ADDRESS))]
        );
    }
}

#[test]
fn a_call_and_a_stored_address_keep_the_entry_reached_by_a_branch() {
    // test eax, eax; je 0x10; call 0x10; ret. Both paths lead to the same entry.
    let mut bytes = vec![0x85, 0xc0, 0x74, 0x0c, 0xe8, 7, 0, 0, 0, 0xc3];
    bytes.resize(0x10, 0x90);
    bytes.extend_from_slice(&LEAF);
    let analysis = analyze(&code_and_data_image(&bytes, &words(&[encoded(0x10)])));
    assert_eq!(
        entries(&analysis, SeedOrigin::StoredAddress),
        [(0x10, Some(DATA_ADDRESS))]
    );
    assert_eq!(
        entries(&analysis, SeedOrigin::DirectCall),
        [(0x10, Some(SMALL_IMAGE_TEXT_ADDRESS + 4))]
    );
}

#[test]
fn a_block_that_its_function_reveals_later_states_no_function() {
    // 1: test eax, eax; je 8; xor eax, eax; ret. 8: mov eax, [esp + 4]; ret. 0xd: call 1; ret.
    let analysis = analyze(&code_and_data_image(
        &code(&[
            (0, &[0xc3, 0x85, 0xc0, 0x74, 0x03, 0x33, 0xc0, 0xc3]),
            (8, &LEAF),
            (0xd, &[0xe8, 0xef, 0xff, 0xff, 0xff, 0xc3]),
        ]),
        &words(&[encoded(8), encoded(0xd)]),
    ));
    let found: Vec<_> = analysis
        .functions
        .iter()
        .map(|function| function.entry.get() - SMALL_IMAGE_TEXT_ADDRESS)
        .collect();
    assert_eq!(found, [0, 1, 0xd]);
    let block = VirtualAddress::new(SMALL_IMAGE_TEXT_ADDRESS + 8);
    assert!(
        analysis.functions[1]
            .blocks
            .iter()
            .any(|found| found.start == block)
    );
}

#[test]
fn a_frame_that_a_function_opens_after_other_instructions_states_no_function() {
    // 1: push ecx; lea ecx, [esp + 8]; push ebp; mov ebp, esp; pop ebp; pop ecx; ret. 0x10: call 1; ret.
    let parts = [
        (
            0,
            &[
                0xc3, 0x51, 0x8d, 0x4c, 0x24, 8, 0x55, 0x8b, 0xec, 0x5d, 0x59, 0xc3,
            ][..],
        ),
        (0x10, &[0xe8, 0xec, 0xff, 0xff, 0xff, 0xc3]),
    ];
    assert_eq!(functions_of(&parts, &words(&[encoded(0x10)])), [0, 1, 0x10]);
}

#[test]
fn a_function_after_a_call_that_never_returns_and_filler_stays_a_function() {
    // 0: call 0x40; lea esi, [esi]; nop; 0x0c: push ebp; mov ebp, esp; pop ebp; ret. 0x40: int3.
    let parts = [
        (
            0,
            &[
                0xe8, 0x3b, 0, 0, 0, 0x8d, 0xb6, 0, 0, 0, 0, 0x90, 0x55, 0x8b, 0xec, 0x5d, 0xc3,
            ][..],
        ),
        (0x40, &[0xcc]),
    ];
    assert_eq!(
        functions_of(&parts, &words(&[encoded(0x0c)])),
        [0, 0x0c, 0x40]
    );
}

#[test]
fn a_function_that_another_one_ends_in_by_a_conditional_jump_stays() {
    // test eax, eax; jne 0x20; ret, then linker filler up to the function.
    assert_eq!(
        stored(
            &code(&[(0, &[0x85, 0xc0, 0x75, 0x1c, 0xc3]), (0x20, &LEAF)]),
            &words(&[encoded(0x20)])
        ),
        [(0x20, Some(DATA_ADDRESS))]
    );
}

#[test]
fn a_routine_whose_loop_returns_to_its_first_instruction_stays_a_function() {
    // dec ecx; jne to the start; ret.
    assert_eq!(
        stored(
            &code(&[(0, &[0xc3]), (0x23, &[0x49, 0x75, 0xfd, 0xc3])]),
            &words(&[encoded(0x23)])
        ),
        [(0x23, Some(DATA_ADDRESS))]
    );
}

#[test]
fn an_address_in_data_is_refused_when_no_routine_stands_there() {
    for (body, reason) in [
        (&[0x8b, 0x45, 0x08, 0xc3][..], "uses the frame of a caller"),
        (&[0x40, 0x40, 0x0f, 0xff], "does not decode"),
        (&[0x8d, 0x49, 0x00, 0xc3], "starts with alignment"),
        (&[0x74, 0x01, 0xb8, 0xc3, 0, 0, 0, 0xc3], "overlaps itself"),
        (&[0xe8, 0, 0, 0, 0x10, 0xc3], "calls outside the code"),
        (&[0x40, 0x40, 0x40, 0xcc], "runs into filler"),
    ] {
        assert_eq!(
            stored(
                &code(&[(0, &[0xc3]), (0x23, body)]),
                &words(&[encoded(0x23)])
            ),
            [],
            "{reason}"
        );
    }
}

#[test]
fn a_routine_with_a_frame_of_its_own_or_of_a_helper_stands() {
    for body in [
        // push ebp; mov ebp, esp; mov eax, [ebp + 8]; pop ebp; ret
        &[0x55, 0x8b, 0xec, 0x8b, 0x45, 0x08, 0x5d, 0xc3][..],
        // push 8; call 0x60; mov eax, [ebp + 8]; ret
        &[0x6a, 0x08, 0xe8, 0x36, 0, 0, 0, 0x8b, 0x45, 0x08, 0xc3],
    ] {
        assert_eq!(
            stored(
                &code(&[
                    (0, &[0xc3]),
                    (0x23, body),
                    (0x60, &[&FRAME_HELPER[..], &[0xc3]].concat())
                ]),
                &words(&[encoded(0x23)])
            ),
            [(0x23, Some(DATA_ADDRESS))]
        );
    }
}

#[test]
fn an_address_an_instruction_copies_states_the_routine_it_points_to() {
    // push 0x401023; mov [0x402000], 0x401033; mov eax, 0x401043; ret
    let mut start = vec![0x68];
    start.extend(encoded(0x23).to_le_bytes());
    start.extend([0xc7, 0x05]);
    start.extend(u32::try_from(DATA_ADDRESS).unwrap().to_le_bytes());
    start.extend(encoded(0x33).to_le_bytes());
    start.push(0xb8);
    start.extend(encoded(0x43).to_le_bytes());
    start.push(0xc3);
    let analysis = analyze(&code_and_data_image(
        &code(&[(0, &start), (0x23, &LEAF), (0x33, &LEAF), (0x43, &LEAF)]),
        &[],
    ));
    assert_eq!(
        entries(&analysis, SeedOrigin::OperandAddress),
        [
            (0x23, Some(SMALL_IMAGE_TEXT_ADDRESS)),
            (0x33, Some(SMALL_IMAGE_TEXT_ADDRESS + 5)),
            (0x43, Some(SMALL_IMAGE_TEXT_ADDRESS + 15)),
        ]
    );
}

#[test]
fn an_operand_of_arithmetic_and_a_copied_inner_address_state_no_entry() {
    // cmp eax, 0x401023; mov eax, 0x401034; ret
    let mut start = vec![0x3d];
    start.extend(encoded(0x23).to_le_bytes());
    start.push(0xb8);
    start.extend(encoded(0x34).to_le_bytes());
    start.push(0xc3);
    let analysis = analyze(&code_and_data_image(
        &code(&[(0, &start), (0x23, &LEAF), (0x33, &LEAF)]),
        &[],
    ));
    assert_eq!(entries(&analysis, SeedOrigin::OperandAddress), []);
}

#[test]
fn an_aligned_block_that_rejoins_a_guarded_switch_is_part_of_the_unreached_function() {
    // The first guard jumps straight to the byte lookup. A case loops back through a reload.
    // The reload after alignment is not a second entry with an unbounded index.
    let mut bytes = code(&[
        (0, &[0xc3]),
        (0x10, &[0x83, 0xf8, 2, 0x76, 0x1f, 0xc3]),
        (0x30, &[0x8b, 0x54, 0x24, 4]),
        (0x34, &[0x0f, 0xb6, 0x80, 0x88, 0x10, 0x40, 0]),
        (0x3b, &[0xff, 0x24, 0x85, 0x80, 0x10, 0x40, 0]),
        (0x42, &[0x8b, 0x02, 0x83, 0xf8, 2, 0x76, 0xe7, 0xc3]),
        (0x4a, &[0xc3]),
        (0x80, &words(&[encoded(0x42), encoded(0x4a)])),
        (0x88, &[0, 1, 1]),
        (0x90, &LEAF),
    ]);
    bytes[0x16..0x30].fill(0x90);
    let analysis = analyze(&code_and_data_image(&bytes, &[]));
    assert_eq!(functions(&analysis), [0, 0x10, 0x90]);
    assert_eq!(analysis.jump_tables.len(), 1);
    let table = &analysis.jump_tables[0];
    assert_eq!(table.dispatch.get(), SMALL_IMAGE_TEXT_ADDRESS + 0x3b);
    assert_eq!(table.entries.len(), 3);
}

#[test]
fn a_direct_jump_on_the_way_to_a_shared_dispatch_keeps_the_guard() {
    for (link, dispatch) in [
        ([0x90, 0x90], 0x33),
        ([0xeb, 0], 0x33),
        ([0xeb, 0x10], 0x43),
    ] {
        let mut bytes = code(&[
            (0, &[0xc3]),
            (0x10, &[0x83, 0xf8, 2, 0x76, 0x1c, 0xc3]),
            (0x30, &[0x41]),
            (0x31, &link),
            (dispatch, &[0xff, 0x24, 0x85, 0, 0x11, 0x40, 0]),
            (0x61, &[0xc3]),
            (0x71, &[0xc3]),
            (0x81, &[0xc3]),
            (0x100, &words(&[0x61, 0x71, 0x81].map(encoded))),
        ]);
        bytes[1..0x10].fill(0x90);
        bytes[0x16..0x30].fill(0x90);
        let analysis = analyze(&code_and_data_image(&bytes, &[]));
        assert_eq!(functions(&analysis), [0, 0x10], "{link:02x?}");
        assert_eq!(analysis.jump_tables.len(), 1);
        assert_eq!(
            analysis.jump_tables[0].dispatch.get(),
            SMALL_IMAGE_TEXT_ADDRESS + dispatch as u64
        );
        assert_eq!(analysis.jump_tables[0].entries.len(), 3);
    }
}

#[test]
fn sharing_a_return_does_not_hide_an_aligned_function() {
    // The branch at 0x13 shares the return at 0x34 with a separate leaf at 0x30.
    let mut bytes = code(&[
        (0, &[0xc3]),
        (0x10, &[0x83, 0xf8, 2, 0x76, 0x1f, 0xc3]),
        (0x30, &LEAF),
    ]);
    bytes[0x16..0x30].fill(0x90);
    let analysis = analyze(&code_and_data_image(&bytes, &[]));
    assert_eq!(functions(&analysis), [0, 0x10, 0x30]);
}

#[test]
fn a_local_branch_into_the_initial_run_does_not_hide_an_aligned_function() {
    // Both arms of this function end at its own return, right before another aligned leaf.
    let body = [0x85, 0xc9, 0x74, 2, 0x33, 0xc0, 0xc3];
    let mut bytes = code(&[(0, &[0xc3]), (0x10, &body), (0x20, &LEAF)]);
    bytes[1..0x10].fill(0x90);
    let analysis = analyze(&code_and_data_image(&bytes, &[]));
    assert_eq!(functions(&analysis), [0, 0x10, 0x20]);
}

#[test]
fn the_slots_of_a_switch_state_no_entry() {
    // cmp eax, 1; ja 0x20; jmp [eax*4 + data]; 0x20: ret; 0x30 and 0x40: cases after filler.
    let code = code(&[
        (
            0,
            &[
                0x83, 0xf8, 1, 0x77, 0x1b, 0xff, 0x24, 0x85, 0, 0x20, 0x40, 0,
            ],
        ),
        (0x20, &[0xc3]),
        (0x30, &LEAF),
        (0x40, &LEAF),
    ]);
    let analysis = analyze(&code_and_data_image(
        &code,
        &words(&[encoded(0x30), encoded(0x40)]),
    ));
    assert_eq!(analysis.jump_tables.len(), 1);
    assert_eq!(entries(&analysis, SeedOrigin::StoredAddress), []);
    assert_eq!(analysis.functions.len(), 1);
}

#[test]
fn slots_read_before_their_switch_is_known_are_taken_back() {
    // The function of the switch is itself only stated by data, after its own slots.
    let code = code(&[
        (0, &[0xc3]),
        (
            0x50,
            &[
                0x83, 0xf8, 1, 0x77, 0x0b, 0xff, 0x24, 0x85, 0, 0x20, 0x40, 0, 0xc3, 0xcc, 0xcc,
                0xcc, 0xc3,
            ],
        ),
        (0x30, &LEAF),
        (0x40, &LEAF),
    ]);
    let analysis = analyze(&code_and_data_image(
        &code,
        &words(&[encoded(0x30), encoded(0x40), encoded(0x50)]),
    ));
    assert_eq!(analysis.jump_tables.len(), 1);
    assert_eq!(
        entries(&analysis, SeedOrigin::StoredAddress),
        [(0x50, Some(DATA_ADDRESS + 8))]
    );
    assert_eq!(analysis.functions.len(), 2);
}

#[test]
fn a_jump_past_filler_or_past_an_entry_reaches_another_function() {
    // call 0x10; jmp 0x20
    let analysis = analyze(&code_and_data_image(
        &code(&[
            (0, &[0xe8, 0x0b, 0, 0, 0, 0xeb, 0x19]),
            (0x10, &[0xc3]),
            (0x20, &LEAF),
        ]),
        &[],
    ));
    assert_eq!(
        entries(&analysis, SeedOrigin::JumpTarget),
        [(0x20, Some(SMALL_IMAGE_TEXT_ADDRESS + 5))]
    );
    // jmp 3; ret; 3: the leaf follows a return inside one function.
    let analysis = analyze(&code_and_data_image(
        &code(&[(0, &[0xeb, 1, 0xc3]), (3, &LEAF)]),
        &[],
    ));
    assert_eq!(entries(&analysis, SeedOrigin::JumpTarget), []);
}

#[test]
fn a_routine_between_functions_is_found_by_its_place() {
    // 0x10: a leaf after filler; 0x15: directly after it, push ecx; call 0; pop ecx; ret.
    let analysis = analyze(&code_and_data_image(
        &code(&[
            (0, &[0xc3]),
            (0x10, &LEAF),
            (0x15, &[0x51, 0xe8, 0xe5, 0xff, 0xff, 0xff, 0x59, 0xc3]),
        ]),
        &[],
    ));
    assert_eq!(
        entries(&analysis, SeedOrigin::UnreachedCode),
        [(0x10, None), (0x15, None)]
    );
}

#[test]
fn a_routine_after_one_without_support_is_still_found() {
    // 1: a leaf right after a return, which uses nothing known; 6: push ecx; call 0; pop ecx; ret.
    let analysis = analyze(&code_and_data_image(
        &code(&[
            (0, &[0xc3]),
            (1, &LEAF),
            (6, &[0x51, 0xe8, 0xf4, 0xff, 0xff, 0xff, 0x59, 0xc3]),
        ]),
        &[],
    ));
    assert_eq!(entries(&analysis, SeedOrigin::UnreachedCode), [(6, None)]);
}

#[test]
fn unreached_bytes_without_the_place_or_the_shape_of_a_function_state_no_entry() {
    for (offset, body, reason) in [
        (2, &LEAF[..], "follows a return and uses nothing known"),
        (0x13, &LEAF, "is not aligned"),
        (
            0x10,
            &[0x8b, 0x45, 0x08, 0xc3],
            "uses the frame of a caller",
        ),
        (0x10, &[0xeb, 0xef, 0xcc], "enters recovered code"),
    ] {
        let analysis = analyze(&code_and_data_image(
            &code(&[(0, &[0x40, 0xc3]), (offset, body)]),
            &[],
        ));
        let expected: &[(u64, Option<u64>)] = &[];
        assert_eq!(
            entries(&analysis, SeedOrigin::UnreachedCode),
            expected,
            "{reason}"
        );
    }
}

#[test]
fn a_routine_without_support_is_read_once_however_long_the_search_goes_on() {
    // 1: a leaf right after a return, which uses nothing known; 0x20: an aligned leaf, which adds a round.
    let readings = |parts: &[(usize, &[u8])]| {
        let decoder = CountingDecoder::default();
        let analysis = analyze_with(&code_and_data_image(&code(parts), &[]), &decoder);
        let readings = decoder.readings.lock().unwrap();
        (
            entries(&analysis, SeedOrigin::UnreachedCode).len(),
            readings.get(&(SMALL_IMAGE_TEXT_ADDRESS + 1)).copied(),
        )
    };
    let (found_alone, read_alone) = readings(&[(0, &[0xc3]), (1, &LEAF)]);
    let (found_beside, read_beside) = readings(&[(0, &[0xc3]), (1, &LEAF), (0x20, &LEAF)]);
    assert_eq!((found_alone, found_beside), (0, 1));
    assert_eq!(read_alone, read_beside);
}

/// Code offsets of every function of the report.
fn functions(analysis: &StaticAnalysis) -> Vec<u64> {
    analysis
        .functions
        .iter()
        .map(|function| function.entry.get() - SMALL_IMAGE_TEXT_ADDRESS)
        .collect()
}

fn functions_of(parts: &[(usize, &[u8])], data: &[u8]) -> Vec<u64> {
    functions(&analyze(&code_and_data_image(&code(parts), data)))
}

#[test]
fn a_landing_pad_whose_address_a_function_stores_is_no_function() {
    // sub esp, 0x1c; mov [esp + 4], 0x401023; add esp, 0x1c; ret
    let mut start = vec![0x83, 0xec, 0x1c, 0xc7, 0x44, 0x24, 4];
    start.extend(encoded(0x23).to_le_bytes());
    start.extend([0x83, 0xc4, 0x1c, 0xc3]);
    for pad in [
        // mov [esp], eax; add esp, 0x1c; ret
        &[0x89, 0x04, 0x24, 0x83, 0xc4, 0x1c, 0xc3][..],
        // add esp, 0x1c; ret
        &[0x83, 0xc4, 0x1c, 0xc3],
        // mov esi, eax; ret
        &[0x8b, 0xf0, 0xc3],
    ] {
        assert_eq!(
            functions_of(&[(0, &start), (0x23, pad)], &[]),
            [0],
            "{pad:02x?}"
        );
    }
}

#[test]
fn a_handler_linked_into_the_chain_of_exception_frames_is_no_function() {
    // xor eax, eax; push 0x401023; push fs:[eax]; mov fs:[eax], esp; call 0x40; ret. 0x23: jmp 0x40.
    let mut start = vec![0x33, 0xc0, 0x68];
    start.extend(encoded(0x23).to_le_bytes());
    start.extend([
        0x64, 0xff, 0x30, 0x64, 0x89, 0x20, 0xe8, 0x2e, 0, 0, 0, 0xc3,
    ]);
    let handler = [0xe9, 0x18, 0, 0, 0];
    assert_eq!(
        functions_of(&[(0, &start), (0x23, &handler), (0x40, &LEAF)], &[]),
        [0, 0x40]
    );
}

#[test]
fn the_cases_of_a_switch_that_nothing_found_yet_are_no_functions() {
    // Three cases that use a value of the function around them, and one that would stand alone.
    let case = [0x8b, 0x00, 0xc3];
    let parts = [
        (0, &[0xc3][..]),
        (0x40, &case),
        (0x44, &case),
        (0x48, &case),
        (0x4c, &[0x33, 0xc0, 0xc3]),
    ];
    let table = [0x40, 0x4c, 0x44, 0x48].map(encoded);
    let analysis = analyze(&code_and_data_image(&code(&parts), &words(&table)));
    assert_eq!(entries(&analysis, SeedOrigin::StoredAddress), []);
    assert_eq!(functions(&analysis), [0]);
}

fn single_stored_entry(body: &[u8]) -> Vec<(u64, Option<u64>)> {
    let bytes = code(&[(0, &[0xc3, 0, 0]), (0x4b, body)]);
    stored(&bytes, &words(&[encoded(0x4b)]))
}

#[test]
fn a_pop_to_memory_cannot_replace_the_return_address_of_a_stored_entry() {
    // At depth eight, POP through ESP addresses the stack after removing its operand.
    let entry = |pop: &[u8]| {
        single_stored_entry(&[&[0x55, 0x6a, 0, 0x8b, 0xec][..], pop, &[0x5d, 0xc3]].concat())
    };
    assert_eq!(entry(&[0x59]), [(0x4b, Some(DATA_ADDRESS))]);
    for pop in [
        &[0x8f, 0x45, 8][..],
        &[0x8f, 0x44, 0x24, 4],
        &[0x36, 0x8f, 0x45, 8],
        &[0x36, 0x8f, 0x44, 0x24, 4],
    ] {
        assert_eq!(entry(pop), [], "{pop:02x?}");
    }
}

#[test]
fn a_partial_store_to_the_return_address_invalidates_a_mixed_argument_entry() {
    // An explicit SS selects the same segment as the implicit stack access.
    for prefix in [&[][..], &[0x36]] {
        let entry = |offset| {
            single_stored_entry(
                &[
                    &[0x51, 0x8b, 0x54, 0x24, 8, 0x01, 0xd0][..],
                    prefix,
                    &[0xc6, 0x44, 0x24, offset, 0xff, 0x59, 0xc2, 4, 0],
                ]
                .concat(),
            )
        };
        for offset in [3, 8] {
            assert_eq!(
                entry(offset),
                [(0x4b, Some(DATA_ADDRESS))],
                "{prefix:02x?} {offset}"
            );
        }
        for offset in [7, 6, 5, 4] {
            assert_eq!(entry(offset), [], "{prefix:02x?} {offset}");
        }
    }
}

#[test]
fn a_short_return_does_not_release_the_arguments_of_a_32_bit_caller() {
    let body = [0x51, 0x8b, 0x54, 0x24, 8, 0x01, 0xd0, 0x59];
    let entry = |ret: &[u8]| single_stored_entry(&[body.as_slice(), ret].concat());
    assert_eq!(entry(&[0xc2, 4, 0]), [(0x4b, Some(DATA_ADDRESS))]);
    assert_eq!(entry(&[0x66, 0xc2, 4, 0]), []);
}

#[test]
fn a_table_can_name_functions_that_take_the_accumulator_and_release_their_stack_arguments() {
    // Each body saves EBX, stores two arguments through EAX, restores EBX and returns.
    let table = words(&[0x4c, 0x60, 0x74].map(encoded));
    let entries_for = |first, second, released| {
        let body = [
            0x53, 0x8b, 0x5c, 0x24, first, 0x8b, 0x54, 0x24, second, 0x89, 0x58, 0x38, 0x89, 0x50,
            0x3c, 0x5b, 0xc2, released, 0,
        ];
        let bytes = code(&[
            (0, &[0xc3][..]),
            (0x4c, &body),
            (0x60, &body),
            (0x74, &body),
        ]);
        stored(&bytes, &table)
    };

    assert_eq!(
        entries_for(8, 12, 8),
        [
            (0x4c, Some(DATA_ADDRESS)),
            (0x60, Some(DATA_ADDRESS + 4)),
            (0x74, Some(DATA_ADDRESS + 8)),
        ]
    );
    // No cleanup, only a part of the arguments, or just a read of the return address.
    for (first, second, released) in [(8, 12, 0), (12, 8, 4), (4, 4, 8)] {
        assert_eq!(
            entries_for(first, second, released),
            [],
            "{first} {second} {released}"
        );
    }
}

#[test]
fn a_table_of_functions_stays_one_when_code_already_jumps_to_some_of_them() {
    // 0: jmp 0x20, which the table holds three times beside 0x40, and which follows jmp edx.
    let parts = [
        (0, &[0xe9, 0x1b, 0, 0, 0][..]),
        (0x1e, &[0xff, 0xe2]),
        (0x20, &LEAF),
        (0x40, &LEAF),
    ];
    let table = [0x20, 0x20, 0x40, 0x20].map(encoded);
    let analysis = analyze(&code_and_data_image(&code(&parts), &words(&table)));
    assert_eq!(
        entries(&analysis, SeedOrigin::StoredAddress)
            .into_iter()
            .filter(|(entry, _)| *entry == 0x40)
            .count(),
        1
    );
}

#[test]
fn numbers_whose_neighbours_point_inside_instructions_state_no_function() {
    // Three assignments and a return, then a routine of its own at 0x18.
    let start = [0xb8, 0, 0, 0, 0, 0xb8, 0, 0, 0, 0, 0xb8, 0, 0, 0, 0, 0xc3];
    let code = code(&[(0, &start), (0x18, &LEAF)]);
    assert_eq!(
        stored(&code, &words(&[1, 6, 0x18, 0xb].map(encoded))),
        [],
        "a ramp"
    );
    assert_eq!(
        stored(&code, &words(&[1, 0x18].map(encoded))),
        [(0x18, Some(DATA_ADDRESS + 4))],
        "one number beside an address"
    );
}

#[test]
fn text_that_runs_on_into_a_function_is_no_function() {
    // `VC20XC00` before push ebp; mov ebp, esp; pop ebp; ret.
    let parts = [
        (0, &[0xc3][..]),
        (1, b"VC20XC00"),
        (9, &[0x55, 0x8b, 0xec, 0x5d, 0xc3]),
    ];
    assert_eq!(functions_of(&parts, &[]), [0, 9]);
}

#[test]
fn a_block_after_the_last_return_of_a_function_is_no_function() {
    for (block, reason) in [
        // mov esi, eax; push esi; call 0x40; int3
        (
            &[0x8b, 0xf0, 0x56, 0xe8, 0x32, 0, 0, 0, 0xcc][..],
            "a landing pad",
        ),
        // add esp, 0x18; pop ebx; jmp 0x40
        (
            &[0x83, 0xc4, 0x18, 0x5b, 0xe9, 0x31, 0, 0, 0],
            "gives back a stack it did not take",
        ),
        // push eax; call 0x40; int3
        (
            &[0x50, 0xe8, 0x34, 0, 0, 0, 0xcc],
            "never leaves and never returns",
        ),
    ] {
        let parts = [
            (0, &[0xe8, 0x3b, 0, 0, 0, 0xc3][..]),
            (6, block),
            (0x40, &LEAF),
        ];
        assert_eq!(functions_of(&parts, &[]), [0, 0x40], "{reason}");
    }
}

#[test]
fn a_jump_over_the_filler_behind_a_function_is_no_function() {
    // jmp 0x20, then jmp 0x10 over filler. 0x20: call 0x10; ret.
    let end = [
        0xe9, 0x1b, 0, 0, 0, 0xeb, 0x09, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90,
    ];
    let parts = [
        (0, &end[..]),
        (0x10, &LEAF),
        (0x20, &[0xe8, 0xeb, 0xff, 0xff, 0xff, 0xc3]),
    ];
    assert_eq!(functions_of(&parts, &[]), [0, 0x10, 0x20]);
}

#[test]
fn a_block_that_the_cold_part_of_a_function_jumps_back_to_is_no_function() {
    let parts = [
        // call 0x30; push ebx; test eax, eax; jne 0x50; pop ebx; ret
        (
            0,
            &[
                0xe8, 0x2b, 0, 0, 0, 0x53, 0x85, 0xc0, 0x75, 0x46, 0x5b, 0xc3,
            ][..],
        ),
        // mov eax, ebx; pop ebx; ret
        (0x10, &[0x8b, 0xc3, 0x5b, 0xc3]),
        (0x30, &LEAF),
        // inc eax; jmp 0x10
        (0x50, &[0x40, 0xe9, 0xba, 0xff, 0xff, 0xff]),
    ];
    assert_eq!(functions_of(&parts, &[]), [0, 0x30]);
}

#[test]
fn a_call_of_the_next_instruction_states_no_function() {
    // call the next instruction; pop eax; ret
    assert_eq!(
        functions_of(&[(0, &[0xe8, 0, 0, 0, 0, 0x58, 0xc3])], &[]),
        [0]
    );
}

/// `ret`, then the filler that an assembler writes up to the next aligned address.
const RETURN_AND_LONG_FILLER: [u8; 16] = [
    0xc3, 0x8d, 0xb4, 0x26, 0, 0, 0, 0, 0x90, 0x8d, 0xb4, 0x26, 0, 0, 0, 0,
];

#[test]
fn a_function_behind_long_no_operations_is_found_by_an_address_and_by_its_place() {
    let parts = [(0, &RETURN_AND_LONG_FILLER[..]), (0x10, &LEAF)];
    let analysis = analyze(&code_and_data_image(
        &code(&parts),
        &words(&[encoded(0x10)]),
    ));
    assert_eq!(
        entries(&analysis, SeedOrigin::StoredAddress),
        [(0x10, Some(DATA_ADDRESS))]
    );
    let analysis = analyze(&code_and_data_image(&code(&parts), &[]));
    assert_eq!(
        entries(&analysis, SeedOrigin::UnreachedCode),
        [(0x10, None)]
    );
}

#[test]
fn a_function_behind_a_call_that_never_returns_and_long_no_operations_is_found_by_an_address() {
    // push ecx; call 0x30; lea esi, [esi + 0], twice; 0x10: the function. 0x30: int3.
    let start = [
        0x51, 0xe8, 0x2a, 0, 0, 0, 0x8d, 0x74, 0x26, 0, 0x8d, 0xb6, 0, 0, 0, 0,
    ];
    let parts = [(0, &start[..]), (0x10, &LEAF), (0x30, &[0xcc])];
    let analysis = analyze(&code_and_data_image(
        &code(&parts),
        &words(&[encoded(0x10)]),
    ));
    assert_eq!(
        entries(&analysis, SeedOrigin::StoredAddress),
        [(0x10, Some(DATA_ADDRESS))]
    );
}

#[test]
fn a_function_without_a_frame_register_calls_the_stack_probe_and_uses_its_stack() {
    let probe = [
        // push ecx; lea ecx, [esp + 4]; sub ecx, eax; sbb eax, eax; not eax; and ecx, eax
        0x51, 0x8d, 0x4c, 0x24, 4, 0x2b, 0xc8, 0x1b, 0xc0, 0xf7, 0xd0, 0x23, 0xc8,
        // mov eax, esp; and eax, -0x1000; cmp ecx, eax; jb to the last three instructions
        0x8b, 0xc4, 0x25, 0, 0xf0, 0xff, 0xff, 0x3b, 0xc8, 0x72, 0x0a,
        // mov eax, ecx; pop ecx; xchg esp, eax; mov eax, [eax]; mov [esp], eax; ret
        0x8b, 0xc1, 0x59, 0x94, 0x8b, 0, 0x89, 0x04, 0x24, 0xc3,
        // sub eax, 0x1000; test [eax], eax; jmp to the comparison
        0x2d, 0, 0x10, 0, 0, 0x85, 0, 0xeb, 0xe9,
    ];
    let parts = [
        // call 0x60; ret
        (0, &[0xe8, 0x5b, 0, 0, 0, 0xc3][..]),
        // mov eax, 0x10; call 0x60; mov [esp], ecx; add esp, 0x10; ret
        (
            0x40,
            &[
                0xb8, 0x10, 0, 0, 0, 0xe8, 0x16, 0, 0, 0, 0x89, 0x0c, 0x24, 0x83, 0xc4, 0x10, 0xc3,
            ],
        ),
        (0x60, &probe),
    ];
    let analysis = analyze(&code_and_data_image(
        &code(&parts),
        &words(&[encoded(0x40)]),
    ));
    assert_eq!(
        entries(&analysis, SeedOrigin::StoredAddress),
        [(0x40, Some(DATA_ADDRESS))]
    );
}

/// Code that calls twenty functions with the given body and holds one more, which only data names, at 0x300.
fn program_of(body: &[u8], stored: &[u8]) -> Vec<u8> {
    let mut code = vec![0xcc; 0x400];
    for index in 0..20 {
        let (call, function) = (index * 5, 0x80 + index * 0x10);
        let distance = u32::try_from(function - (call + 5)).unwrap();
        code[call] = 0xe8;
        code[call + 1..call + 5].copy_from_slice(&distance.to_le_bytes());
        code[function..function + body.len()].copy_from_slice(body);
    }
    code[100] = 0xc3;
    code[0x300..0x300 + stored.len()].copy_from_slice(stored);
    code
}

#[test]
fn the_called_functions_of_a_program_tell_which_registers_it_keeps() {
    // xor ebx, ebx; mov esi, ebx; ret
    let writes = [0x33, 0xdb, 0x8b, 0xf3, 0xc3];
    // push ebx; xor ebx, ebx; pop ebx; ret
    let keeps = [0x53, 0x33, 0xdb, 0x5b, 0xc3];
    // xor ebx, ebx; ret
    let stored_body = [0x33, 0xdb, 0xc3];
    for (body, expected) in [
        (&writes[..], &[(0x300, Some(DATA_ADDRESS))][..]),
        (&keeps, &[]),
    ] {
        assert_eq!(
            stored(&program_of(body, &stored_body), &words(&[encoded(0x300)])),
            expected,
            "{body:02x?}"
        );
    }
}

#[test]
fn a_saved_register_needs_a_whole_slot_in_the_allocated_stack() {
    // All directly called routines preserve EBX.
    let keeps = [0x53, 0x33, 0xdb, 0x5b, 0xc3];
    for prefix in [&[][..], &[0x36]] {
        for (displacement, owned) in [(-4_i8, false), (-1, false), (0, true), (8, false)] {
            // push ecx, mov [esp + displacement], ebx, clobber ebx, release the slot, ret
            let body = [
                &[0x51][..],
                prefix,
                &[
                    0x89,
                    0x5c,
                    0x24,
                    displacement.cast_unsigned(),
                    0x33,
                    0xdb,
                    if owned { 0x5b } else { 0x59 },
                    0xc3,
                ],
            ]
            .concat();
            let found = stored(&program_of(&keeps, &body), &words(&[encoded(0x300)]));
            let expected = if owned {
                &[(0x300, Some(DATA_ADDRESS))][..]
            } else {
                &[]
            };
            assert_eq!(found, expected, "{body:02x?}");
        }
    }
}

#[test]
fn the_register_convention_only_learns_saves_in_owned_stack_slots() {
    let candidate = [0x33, 0xdb, 0xc3];
    for prefix in [&[][..], &[0x36]] {
        for (displacement, owned) in [(0_u8, true), (0xfc, false)] {
            // The twenty callees write EBX to a slot, then overwrite the register.
            let body = [
                &[0x51][..],
                prefix,
                &[
                    0x89,
                    0x5c,
                    0x24,
                    displacement,
                    0x33,
                    0xdb,
                    if owned { 0x5b } else { 0x59 },
                    0xc3,
                ],
            ]
            .concat();
            let found = stored(&program_of(&body, &candidate), &words(&[encoded(0x300)]));
            let expected = if owned {
                &[][..]
            } else {
                &[(0x300, Some(DATA_ADDRESS))][..]
            };
            assert_eq!(found, expected, "{body:02x?}");
        }
    }
}

#[test]
fn a_loop_can_push_more_than_one_argument_before_a_known_return() {
    // The branch repeats either PUSH EAX and DEC ECX, or just DEC ECX.
    // RET 8 at 0x80 consumes two arguments. Only the first loop leaves the saved EBX for POP.
    for count in [0, 1, 2, 3] {
        for branch in [0xfc, 0xfd] {
            let caller = [
                0x53, 0xb9, count, 0, 0, 0, 0x50, 0x49, 0x75, branch, 0xe8, 0x71, 0xfd, 0xff, 0xff,
                0x5b, 0xc3,
            ];
            let program = program_of(&[0xc2, 8, 0], &caller);
            let expected = if branch == 0xfc && count == 2 {
                &[(0x300, Some(DATA_ADDRESS))][..]
            } else {
                &[][..]
            };
            assert_eq!(
                stored(&program, &words(&[encoded(0x300)])),
                expected,
                "count {count}, branch {branch:x}"
            );
        }
    }
}

#[test]
fn a_loop_can_release_several_slots_before_the_epilogue() {
    // Two temporary slots above the saved EBX. Only a loop that includes POP EAX releases both.
    for count in [0, 1, 2, 3] {
        for branch in [0xfc, 0xfd] {
            let caller = [
                0x53, 0x50, 0x50, 0xb9, count, 0, 0, 0, 0x58, 0x49, 0x75, branch, 0x5b, 0xc3,
            ];
            let program = program_of(&[0xc3], &caller);
            let expected = if branch == 0xfc && count == 2 {
                &[(0x300, Some(DATA_ADDRESS))][..]
            } else {
                &[][..]
            };
            assert_eq!(
                stored(&program, &words(&[encoded(0x300)])),
                expected,
                "count {count}, branch {branch:x}"
            );
        }
    }
}

#[test]
fn a_counted_loop_cannot_pop_the_return_address_even_if_it_pushes_again() {
    // Two slots and two iterations. The final depth would be zero, but the
    // second POP EDX takes the return address before PUSH EAX replaces it.
    let caller = [
        0x50, 0x50, 0xb9, 2, 0, 0, 0, 0x58, 0x5a, 0x50, 0x49, 0x75, 0xfa, 0xc3,
    ];
    let program = program_of(&[0xc3], &caller);
    assert_eq!(stored(&program, &words(&[encoded(0x300)])), []);
}

#[test]
fn a_store_must_miss_the_return_address_on_every_iteration_of_a_counted_loop() {
    // All directly called routines preserve EBX. Each iteration pops one or
    // three slots before storing ECX. One slot remains for the final EBX save.
    let keeps = [0x53, 0x33, 0xdb, 0x5b, 0xc3];
    for (count, pops, displacement, valid) in [
        // Return address at ESP + 8, then ESP + 4.
        (2_u8, 1_u8, 0, true),
        (2, 1, 1, false),
        (2, 1, 4, false),
        (2, 1, 12, true),
        // Only the middle visit has the return address at ESP + 8.
        (3, 1, 8, false),
        (3, 1, 0, true),
        // ESP + 28, ESP + 16, ESP + 4. A whole store fits in either gap.
        (3, 3, 5, false),
        (3, 3, 8, true),
        (3, 3, 12, true),
        (3, 3, 13, false),
        (3, 3, 16, false),
        (3, 3, 20, true),
    ] {
        let mut caller = vec![0x50; usize::from(count * pops) + 1];
        caller.extend_from_slice(&[0xb9, count, 0, 0, 0]);
        caller.extend(std::iter::repeat_n(0x58, usize::from(pops)));
        // MOV [ESP + displacement], ECX and DEC ECX. JNZ returns to the first POP.
        caller.extend_from_slice(&[
            0x89,
            0x4c,
            0x24,
            displacement,
            0x49,
            0x75,
            (7 + pops).wrapping_neg(),
        ]);
        caller.extend_from_slice(&[0x89, 0x1c, 0x24, 0x33, 0xdb, 0x5b, 0xc3]);
        let program = program_of(&keeps, &caller);
        let expected = if valid {
            &[(0x300, Some(DATA_ADDRESS))][..]
        } else {
            &[][..]
        };
        assert_eq!(
            stored(&program, &words(&[encoded(0x300)])),
            expected,
            "{caller:02x?}"
        );
    }
}

#[test]
fn only_the_register_that_controls_the_jump_can_prove_the_number_of_pops() {
    // Two slots must be released. EDX starts at one, two or three. SUB and
    // the near JNZ test the same counter as DEC and the short form.
    for count in [1, 2, 3] {
        let caller = [
            0x53, 0x50, 0x50, 0xba, count, 0, 0, 0, 0x58, 0x83, 0xea, 1, 0x0f, 0x85, 0xf6, 0xff,
            0xff, 0xff, 0x5b, 0xc3,
        ];
        let program = program_of(&[0xc3], &caller);
        let expected = if count == 2 {
            &[(0x300, Some(DATA_ADDRESS))][..]
        } else {
            &[][..]
        };
        assert_eq!(
            stored(&program, &words(&[encoded(0x300)])),
            expected,
            "{count}"
        );
    }

    // ECX starts at one, but the jump tests EDX, whose initial value is unknown.
    // Two iterations remain possible. A partial write also invalidates a literal.
    for body in [
        &[0x58, 0x49, 0x4a, 0x75, 0xfb][..],
        &[0x88, 0xd1, 0x58, 0x49, 0x75, 0xfc][..],
    ] {
        let mut caller = vec![0x53, 0x50, 0x50, 0xb9, 1, 0, 0, 0];
        caller.extend_from_slice(body);
        caller.extend_from_slice(&[0x5b, 0xc3]);
        let program = program_of(&[0xc3], &caller);
        assert_eq!(
            stored(&program, &words(&[encoded(0x300)])),
            [(0x300, Some(DATA_ADDRESS))],
            "{body:02x?}"
        );
    }
}

#[test]
fn a_known_return_releases_only_the_arguments_above_a_saved_slot() {
    // All twenty callees preserve EBX. Each call in the candidate reaches the first at 0x80.
    let plain = [0x53, 0x33, 0xdb, 0x5b, 0xc3];
    let releases_four = [0x53, 0x33, 0xdb, 0x5b, 0xc2, 4, 0];
    // Two reachable returns disagree on the cleanup. Neither amount is guaranteed.
    let mixed = [
        0x53, 0x33, 0xdb, 0x5b, 0x85, 0xc0, 0x75, 1, 0xc3, 0xc2, 4, 0,
    ];
    let slot = [0x51, 0xe8, 0x7a, 0xfd, 0xff, 0xff];
    let slot_and_argument = [0x51, 0x51, 0xe8, 0x79, 0xfd, 0xff, 0xff];
    for prefix in [&[][..], &[0x36]] {
        for (callee, setup, owned) in [
            (&plain[..], &slot[..], true),
            (&releases_four, &slot, false),
            (&releases_four, &slot_and_argument, true),
            (&mixed, &slot, false),
        ] {
            // Save EBX at ESP, clobber EBX and restore it from the slot.
            let body = [setup, prefix, &[0x89, 0x1c, 0x24, 0x33, 0xdb, 0x5b, 0xc3]].concat();
            let found = stored(&program_of(callee, &body), &words(&[encoded(0x300)]));
            let expected = if owned {
                &[(0x300, Some(DATA_ADDRESS))][..]
            } else {
                &[][..]
            };
            assert_eq!(found, expected, "{callee:02x?} {body:02x?}");
        }
    }
}

#[test]
fn the_register_convention_recognises_a_save_after_a_balanced_call() {
    // Each witness reserves a slot, calls a bare RET at +14, then saves and restores EBX.
    let keeps = [
        0x51, 0xe8, 8, 0, 0, 0, 0x36, 0x89, 0x1c, 0x24, 0x33, 0xdb, 0x5b, 0xc3, 0xc3,
    ];
    let clobbers = [0x33, 0xdb, 0xc3];
    assert_eq!(
        stored(&program_of(&keeps, &clobbers), &words(&[encoded(0x300)])),
        []
    );
}

#[test]
fn a_function_that_takes_an_argument_in_the_accumulator_is_found_where_only_a_function_can_start() {
    // 0x40: push ebx; mov ebx, eax; mov eax, [ebx]; pop ebx; ret. 0x4b: the same after a weak boundary.
    let body = [0x53, 0x8b, 0xd8, 0x8b, 0x03, 0x5b, 0xc3];
    let parts = [(0, &[0xc3][..]), (0x40, &body), (0x4b, &body)];
    assert_eq!(
        stored(&code(&parts), &words(&[0x40, 0x4b].map(encoded))),
        [(0x40, Some(DATA_ADDRESS))]
    );
}

#[test]
fn an_isolated_aligned_function_can_take_an_argument_in_the_accumulator() {
    // mov ecx, [esp + 8]; lea eax, [ecx + eax * 4]; ret 8
    let body = [0x8b, 0x4c, 0x24, 8, 0x8d, 0x04, 0x81, 0xc2, 8, 0];
    let parts = [(0, &[0xc3][..]), (0x40, &body)];
    let analysis = analyze(&code_and_data_image(&code(&parts), &[]));
    assert_eq!(
        entries(&analysis, SeedOrigin::UnreachedCode),
        [(0x40, None)]
    );
    assert_eq!(functions(&analysis), [0, 0x40]);
}

#[test]
fn aligned_functions_that_take_accumulator_arguments_can_share_a_table() {
    // Each function reads the argument in eax and returns its first field.
    let body = [0x8b, 0x00, 0xc3];
    let parts = [
        (0, &[0xc3][..]),
        (0x40, &body),
        (0x50, &body),
        (0x60, &body),
    ];
    assert_eq!(
        stored(&code(&parts), &words(&[0x60, 0x40, 0x50].map(encoded))),
        [
            (0x40, Some(DATA_ADDRESS + 4)),
            (0x50, Some(DATA_ADDRESS + 8)),
            (0x60, Some(DATA_ADDRESS)),
        ]
    );
}

#[test]
fn a_function_that_sets_the_accumulator_by_arithmetic_takes_no_argument_there() {
    // or eax, -1; ret, after a weak boundary
    let parts = [(0, &[0xc3][..]), (0x13, &[0x83, 0xc8, 0xff, 0xc3])];
    assert_eq!(
        stored(&code(&parts), &words(&[encoded(0x13)])),
        [(0x13, Some(DATA_ADDRESS))]
    );
}

#[test]
fn a_routine_that_enters_known_code_is_found_when_a_later_function_states_it() {
    // 0: ret. 0x10: push 0x401030; push eax; ret, which only its place shows.
    // 0x30: mov ecx, 0x402000; jmp 0x41, inside the function at 0x40, which 0x50 calls and nothing else.
    let mut states = vec![0x68];
    states.extend(encoded(0x30).to_le_bytes());
    states.extend([0x59, 0xe8, 0x25, 0, 0, 0, 0xc3]);
    let parts = [
        (0, &[0xe8, 0x3b, 0, 0, 0, 0xc3][..]),
        (0x30, &[0xb9, 0, 0x20, 0x40, 0, 0xe9, 0x07, 0, 0, 0]),
        (0x40, &[0x90, 0x41, 0x8b, 0xc1, 0xc3]),
        (0x50, &states),
        (0x80, &LEAF),
    ];
    assert_eq!(functions_of(&parts, &[]), [0, 0x30, 0x40, 0x50, 0x80]);
}

#[test]
fn what_follows_a_call_that_never_returns_can_be_another_function() {
    let parts = [
        // push ebp; mov ebp, esp; call 0x80; test eax, eax; je 0x65; pop ebp; ret
        (
            0,
            &[
                0x55, 0x8b, 0xec, 0xe8, 0x78, 0, 0, 0, 0x85, 0xc0, 0x74, 0x59, 0x5d, 0xc3,
            ][..],
        ),
        // 0x40: test ecx, ecx; je 0x60; ret, a function that data names
        (0x40, &[0x85, 0xc9, 0x74, 0x1c, 0xc3]),
        // 0x60: its last part, call 0x90, which never returns; 0x65: a part of the first function
        (0x60, &[0xe8, 0x2b, 0, 0, 0, 0x8b, 0x45, 8, 0x5d, 0xc3]),
        (0x80, &LEAF),
        (0x90, &[0xcc]),
    ];
    let analysis = analyze(&code_and_data_image(
        &code(&parts),
        &words(&[encoded(0x40)]),
    ));
    assert_eq!(
        entries(&analysis, SeedOrigin::StoredAddress),
        [(0x40, Some(DATA_ADDRESS))]
    );
}

#[test]
fn a_chain_that_asks_for_a_search_for_each_function_ends_at_the_limit_and_says_so() {
    // Each function pushes the address of the next one: push next; pop eax; ret.
    let mut code = Vec::new();
    for index in 0..520_u32 {
        code.push(0x68);
        code.extend(encoded((index + 1) * 7).to_le_bytes());
        code.extend([0x58, 0xc3]);
    }
    code.push(0xc3);
    let analysis = analyze(&code_and_data_image(&code, &[]));
    assert!(analysis.functions.len() < 520);
    assert!(analysis.diagnostics.iter().any(|diagnostic| matches!(
        diagnostic.kind,
        AnalysisDiagnosticKind::RoutineSearchStopped
    )));
}

#[test]
fn a_guarded_jump_through_a_table_of_functions_selects_no_cases() {
    let parts = [
        // call 0x40; call 0x50; mov eax, [esp + 4]; cmp eax, 2; ja 0x1c; jmp [eax * 4 + 0x402000]
        (
            0,
            &[
                0xe8, 0x3b, 0, 0, 0, 0xe8, 0x46, 0, 0, 0, 0x8b, 0x44, 0x24, 4, 0x83, 0xf8, 2, 0x77,
                9, 0xff, 0x24, 0x85, 0, 0x20, 0x40, 0, 0xcc, 0xcc, 0xc3,
            ][..],
        ),
        (0x40, &LEAF),
        (0x50, &LEAF),
        (0x60, &LEAF),
    ];
    let analysis = analyze(&code_and_data_image(
        &code(&parts),
        &words(&[0x40, 0x50, 0x60].map(encoded)),
    ));
    assert_eq!(functions(&analysis), [0, 0x40, 0x50, 0x60]);
    assert_eq!(analysis.jump_tables, []);

    // A leaf not reached by position still has its slot, even before the next known entry.
    let mut unaligned = parts;
    unaligned[3] = (0x31, &LEAF);
    for targets in [[0x31, 0x40, 0x50], [0x40, 0x31, 0x50], [0x40, 0x50, 0x31]] {
        let analysis = analyze(&code_and_data_image(
            &code(&unaligned),
            &words(&targets.map(encoded)),
        ));
        assert_eq!(functions(&analysis), [0, 0x31, 0x40, 0x50], "{targets:x?}");
        assert_eq!(analysis.jump_tables, []);
    }

    // Two cases that share a callee still give only one independent target out of two.
    let shared = analyze(&code_and_data_image(
        &code(&parts),
        &words(&[0x40, 0x40, 0x60].map(encoded)),
    ));
    assert_eq!(shared.jump_tables.len(), 1);
    let table = &shared.jump_tables[0];
    assert_eq!(
        table
            .entries
            .iter()
            .map(|entry| entry.target.get())
            .collect::<Vec<_>>(),
        [0x40, 0x40, 0x60].map(|offset| u64::from(encoded(offset)))
    );
}

#[test]
fn the_search_by_place_ends_at_its_limit_and_says_so() {
    // A return, forty jumps to one long block, the block and its return.
    let mut code = vec![0xc3];
    for index in 0..40_i32 {
        code.push(0xe9);
        code.extend((0xd0 - (6 + 5 * index)).to_le_bytes());
    }
    code.resize(0xd0, 0xcc);
    code.extend([0x40; 0x120]);
    code.push(0xc3);
    let analysis = analyze(&code_and_data_image(&code, &[]));
    assert!(analysis.diagnostics.iter().any(|diagnostic| matches!(
        diagnostic.kind,
        AnalysisDiagnosticKind::RoutineSearchStopped
    )));
}

#[test]
fn discovery_limits_preserve_known_entries_and_flag_a_partial_report_until_raised() {
    use precision_resource_bounds::BoundRole;

    let parts = [(0, &RETURN_AND_LONG_FILLER[..]), (0x10, &LEAF)];
    let bytes = code_and_data_image(&code(&parts), &[]);
    let declarations = RecursiveAnalysis::resource_declarations_for(None);
    for bound in [
        ResourceBound::FunctionSearch,
        ResourceBound::FunctionSearchRounds,
    ] {
        assert!(
            declarations
                .iter()
                .any(|entry| entry == (bound, BoundRole::Identity))
        );
        let mut bounds = ResourceBounds::default();
        bounds.set_limit(bound, 0);
        let partial = analyze_with_bounds(&bytes, &IcedDecoder, &bounds);
        assert_eq!(functions(&partial), [0], "{bound}");
        let mut stops = partial.diagnostics.iter().filter(|diagnostic| {
            matches!(
                diagnostic.kind,
                AnalysisDiagnosticKind::RoutineSearchStopped
            )
        });
        let reason = stops.next().unwrap().kind.to_string();
        assert!(reason.contains(bound.name()), "{reason}");
        assert!(stops.next().is_none());

        bounds.set_limit(bound, u64::MAX);
        let complete = analyze_with_bounds(&bytes, &IcedDecoder, &bounds);
        assert_eq!(functions(&complete), [0, 0x10], "{bound}");
        assert!(!complete.diagnostics.iter().any(|diagnostic| matches!(
            diagnostic.kind,
            AnalysisDiagnosticKind::RoutineSearchStopped
        )));
    }
}

#[test]
fn an_unfinished_walk_does_not_prove_a_function_by_its_first_call() {
    // The two jumps need 256 and 255 instructions to reach their common return.
    // The next candidate calls the entry and pops the return address of its caller.
    let mut body = code(&[
        (0, &[0xc3]),
        (1, &[0xe9, 0xfa, 0, 0, 0]),
        (0x10, &[0xe9, 0xec, 0, 0, 0]),
        (0x20, &[0xe8, 0xdb, 0xff, 0xff, 0xff, 0x5b, 0xc3]),
        (0x1fe, &[0xc3]),
    ]);
    body[0x100..0x1fe].fill(0x41);
    let bytes = code_and_data_image(&body, &words(&[1, 0x10, 0x20].map(encoded)));
    for limit in [1, 2] {
        let mut bounds = ResourceBounds::default();
        bounds.set_limit(ResourceBound::FunctionSearch, limit);
        let report = analyze_with_bounds(&bytes, &IcedDecoder, &bounds);
        let found = functions(&report);
        assert!(found.contains(&1) && found.contains(&0x10), "{found:x?}");
        assert!(!found.contains(&0x20), "{limit}: {found:x?}");
        assert_eq!(
            report
                .diagnostics
                .iter()
                .any(|d| matches!(d.kind, AnalysisDiagnosticKind::RoutineSearchStopped)),
            limit == 1
        );
    }
}

#[test]
fn a_search_without_an_initial_entry_also_reports_an_exhausted_round_limit() {
    let mut bytes = precision_fixtures::small_image();
    // The entry RVA of the PE optional header is zero on a library without an entry point.
    bytes[0xa8..0xac].fill(0);
    let mut bounds = ResourceBounds::default();
    bounds.set_limit(ResourceBound::FunctionSearchRounds, 0);
    let report = analyze_with_bounds(&bytes, &IcedDecoder, &bounds);
    assert_eq!(report.functions, []);
    assert!(
        report
            .diagnostics
            .iter()
            .any(
                |diagnostic| diagnostic.address.get() == SMALL_IMAGE_TEXT_ADDRESS
                    && matches!(
                        diagnostic.kind,
                        AnalysisDiagnosticKind::RoutineSearchStopped
                    )
            )
    );
    assert!(functions(&analyze(&bytes)).contains(&0));
}

#[test]
fn slots_refused_by_an_early_register_convention_are_checked_again_after_later_calls() {
    let leaf = [0x33, 0xdb, 0xc3];
    let mut body = code(&[
        (0, &[0xc3, 0, 0]),
        (0x40, &leaf),
        (0x50, &leaf),
        (0x60, &leaf),
        (0x70, &[0x68, 0x80, 0x10, 0x40, 0, 0x58, 0xc3]),
        (0xd0, &[0xc3]),
    ]);
    for index in 0..16 {
        let call = 0x80 + index * 5;
        let destination = 0x100 + index * 16;
        body[call] = 0xe8;
        body[call + 1..call + 5].copy_from_slice(
            &u32::try_from(destination - (call + 5))
                .unwrap()
                .to_le_bytes(),
        );
        body[destination..destination + leaf.len()].copy_from_slice(&leaf);
    }
    let data = words(&[
        encoded(0x40),
        encoded(0x50),
        encoded(0x60),
        0,
        encoded(0x70),
    ]);
    assert_eq!(
        stored(&body, &data),
        [
            (0x40, Some(DATA_ADDRESS)),
            (0x50, Some(DATA_ADDRESS + 4)),
            (0x60, Some(DATA_ADDRESS + 8)),
            (0x70, Some(DATA_ADDRESS + 16))
        ]
    );
}

#[test]
fn writing_only_part_of_the_accumulator_preserves_the_dependence_on_its_upper_bits() {
    // Set AL or AX and then use the full EAX as a pointer.
    for prefix in [&[0x8a, 0xc1][..], &[0x66, 0x8b, 0xc1]] {
        let body = [prefix, &[0x8b, 0x00, 0xc3]].concat();
        let parts = [(0, &[0xc3][..]), (0x4b, &body[..])];
        assert_eq!(stored(&code(&parts), &words(&[encoded(0x4b)])), []);
    }
}

#[test]
fn a_status_word_written_to_ax_supplies_ah_but_does_not_set_a_pointer() {
    // FNSTSW AX and SAHF are a common way to transfer floating point flags.
    let entry = 0x4b;
    let data = words(&[encoded(entry)]);
    let local = [0xdf, 0xe0, 0x9e, 0xc3];
    let pointer = [0xdf, 0xe0, 0x8b, 0x00, 0xc3];
    let slots = |body: &[u8]| stored(&code(&[(0, &[0xc3]), (0x4b, body)]), &data);
    assert_eq!(slots(&local), [(u64::from(entry), Some(DATA_ADDRESS))]);
    assert_eq!(slots(&pointer), []);
}

#[test]
fn a_frame_after_alignment_inside_running_code_stays_in_its_function() {
    // The push of ECX and its pop surround a frame after an alignment instruction.
    for alignment in [&[0x8d, 0x74, 0x26, 0][..], &[0x90], &[0x90, 0x90]] {
        let body = [&[0x51], alignment, &[0x55, 0x8b, 0xec, 0x5d, 0x59, 0xc3]].concat();
        assert_eq!(functions_of(&[(0, &body)], &[]), [0], "{alignment:02x?}");
    }
}
