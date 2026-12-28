//! The code of a function or of a range through the generated Connect services.

use buffa::{Message, MessageField};
use connectrpc::{ConnectError, ErrorCode};
use precision_contract::precision::annotation::v1::{
    CommentAddressRequest, CrossReferenceKind, ReferenceMembership, RenameFunctionRequest,
    SetExtent,
};
use precision_contract::precision::location::v1::{ElementRef, ImageStage, StagedAddress};
use precision_contract::precision::query::v1::{
    CodeLine, CodeResponse, DisassembleFunctionRequest, DisassembleRangeRequest, ReferenceKind,
    RowSupport,
};
use precision_fixtures::{
    SMALL_IMAGE_TEXT_ADDRESS, import_thunk_image, small_image_with_code, switch_image,
};

use crate::support::code_images::{
    FIRST_OF_TWO, SECOND_OF_TWO, SHARED_TAIL, STRING_CALLEE, TEXT_STRING, shared_tail_image,
    string_image,
};
use crate::support::queries::{
    Analysed, boundaries, cross_reference, queried, runtime, switch_targets,
};
use crate::support::query_images::many_pushes_image;
use crate::support::{code_of, human};

const START: u64 = SMALL_IMAGE_TEXT_ADDRESS;
/// Instructions of the long function, enough for a byte bound to cut its page well above one line.
const PUSHES: usize = 60;
/// Bytes of the switch image up to the end of its table.
const TABLE_END: u64 = 0x8c;
/// Where the headers of a small image state the memory size of its code section.
const VIRTUAL_SIZE: std::ops::Range<usize> = 0x180..0x184;
/// The dispatch of the switch image and the destinations of its three cases.
const DISPATCH: u64 = START + 5;
const FIRST_CASE: u64 = START + 0x20;
const SECOND_CASE: u64 = START + 0x30;
/// The destination of the guard of the switch image.
const DEFAULT: u64 = START + 0x40;

fn function_of(input: &str, address: &StagedAddress) -> DisassembleFunctionRequest {
    DisassembleFunctionRequest {
        input: input.to_owned(),
        address: queried(address).into(),
        ..Default::default()
    }
}

fn range_of(input: &str, first: u64, last: u64) -> DisassembleRangeRequest {
    DisassembleRangeRequest {
        input: input.to_owned(),
        first: queried(&runtime(first)).into(),
        last: queried(&runtime(last)).into(),
        ..Default::default()
    }
}

async fn function(
    analysed: &Analysed,
    request: DisassembleFunctionRequest,
) -> Result<CodeResponse, ConnectError> {
    analysed
        .queries()
        .disassemble_function(request)
        .await
        .map(connectrpc::client::UnaryResponse::into_owned)
}

async fn range(
    analysed: &Analysed,
    request: DisassembleRangeRequest,
) -> Result<CodeResponse, ConnectError> {
    analysed
        .queries()
        .disassemble_range(request)
        .await
        .map(connectrpc::client::UnaryResponse::into_owned)
}

/// The whole code of the function at `address`.
async fn code(analysed: &Analysed, address: u64) -> CodeResponse {
    function(analysed, function_of(&analysed.input, &runtime(address)))
        .await
        .unwrap()
}

fn addresses(response: &CodeResponse) -> Vec<u64> {
    response
        .lines
        .iter()
        .map(|line| line.instruction.address)
        .collect()
}

fn line(response: &CodeResponse, address: u64) -> &CodeLine {
    response
        .lines
        .iter()
        .find(|line| line.instruction.address == address)
        .unwrap_or_else(|| panic!("no line at {address:#x} in {:x?}", addresses(response)))
}

/// Every line of every page of `request`, each page holding `page_size` lines at most and `max` bytes.
async fn walk_function(
    analysed: &Analysed,
    address: u64,
    page_size: i32,
    max_page_bytes: Option<u64>,
) -> Vec<CodeLine> {
    let mut lines = Vec::new();
    let mut page_token = String::new();
    loop {
        let page = function(
            analysed,
            DisassembleFunctionRequest {
                page_size,
                page_token: page_token.clone(),
                max_page_bytes,
                ..function_of(&analysed.input, &runtime(address))
            },
        )
        .await
        .unwrap();
        assert!(page.lines.len() <= usize::try_from(page_size).unwrap());
        if let Some(cap) = max_page_bytes {
            assert!(page.encode_to_vec().len() as u64 <= cap);
        }
        assert_eq!(page.refusals.len(), 0);
        lines.extend(page.lines);
        if page.next_page_token.is_empty() {
            return lines;
        }
        page_token = page.next_page_token;
    }
}

#[tokio::test]
async fn a_function_reads_block_by_block_with_its_switch_cases() {
    let analysed = Analysed::new(&switch_image()).await;

    let response = code(&analysed, START).await;

    assert_eq!(
        addresses(&response),
        [
            START,
            START + 3,
            DISPATCH,
            FIRST_CASE,
            FIRST_CASE + 5,
            SECOND_CASE,
            DEFAULT
        ]
    );
    assert_eq!(response.function.entry, START);
    assert_eq!(response.containing_functions, [START]);
    let first = &line(&response, START).instruction;
    assert_eq!(first.bytes, [0x83, 0xf8, 0x02]);
    assert!(first.text.starts_with("cmp eax"), "{}", first.text);
    assert_ne!(first.tokens.len(), 0);
    assert_eq!(response.legend.token_types.len(), 7);

    let blocks: Vec<u64> = response
        .lines
        .iter()
        .filter(|line| line.block.is_set())
        .map(|line| line.instruction.address)
        .collect();
    assert_eq!(blocks, [START, DISPATCH, FIRST_CASE, SECOND_CASE, DEFAULT]);
    for start in blocks {
        let holders: Vec<u64> = line(&response, start)
            .block
            .functions
            .iter()
            .map(|holder| holder.entry)
            .collect();
        assert_eq!(holders, [START], "{start:#x}");
    }

    let dispatch: Vec<(u64, Vec<u32>)> = line(&response, DISPATCH)
        .references
        .iter()
        .filter(|reference| {
            reference.kind.as_known() == Some(ReferenceKind::REFERENCE_KIND_SWITCH_CASE)
        })
        .map(|reference| (reference.destination.address, reference.cases.clone()))
        .collect();
    assert_eq!(dispatch, [(FIRST_CASE, vec![0, 2]), (SECOND_CASE, vec![1])]);
    let sources = |start| {
        line(&response, start)
            .block
            .sources
            .iter()
            .map(|source| {
                (
                    source.source,
                    source.kind.as_known().unwrap(),
                    source.cases.clone(),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        sources(FIRST_CASE),
        [(
            DISPATCH,
            ReferenceKind::REFERENCE_KIND_SWITCH_CASE,
            vec![0, 2]
        )]
    );
    assert_eq!(
        sources(DEFAULT),
        [(START + 3, ReferenceKind::REFERENCE_KIND_BRANCH, vec![])]
    );
}

#[tokio::test]
async fn any_address_inside_a_function_reads_the_code_of_its_entry() {
    let analysed = Analysed::new(&switch_image()).await;
    let whole = code(&analysed, START).await;

    for inside in [DISPATCH, FIRST_CASE + 5, DEFAULT] {
        let response = code(&analysed, inside).await;

        assert_eq!(response.lines, whole.lines, "{inside:#x}");
        assert_eq!(response.address.address, inside);
        assert_eq!(response.function.entry, START);
    }
}

#[tokio::test]
async fn pages_of_a_function_together_are_the_function_and_keep_their_byte_bound() {
    let analysed = Analysed::new(&switch_image()).await;
    let whole = code(&analysed, START).await;

    for page_size in [1, 2, 3, 100] {
        assert_eq!(
            walk_function(&analysed, START, page_size, None).await,
            whole.lines,
            "{page_size}"
        );
    }
}

#[tokio::test]
async fn pages_cut_by_their_byte_bound_keep_it_and_lose_no_line() {
    let analysed = Analysed::new(&many_pushes_image(PUSHES)).await;
    let whole = code(&analysed, START).await;
    assert_eq!(whole.lines.len(), PUSHES + 1);
    assert_eq!(whole.next_page_token, "", "the function fits one page");
    // The bound counts the binary codec of this client.
    let cap = whole.encode_to_vec().len() as u64 / 2;

    let cut = function(
        &analysed,
        DisassembleFunctionRequest {
            max_page_bytes: Some(cap),
            ..function_of(&analysed.input, &runtime(START))
        },
    )
    .await
    .unwrap();

    assert!(cut.lines.len() < whole.lines.len());
    assert_ne!(cut.next_page_token, "");
    assert_eq!(
        walk_function(&analysed, START, 100, Some(cap)).await,
        whole.lines
    );
}

#[tokio::test]
async fn a_token_continues_its_own_request_alone() {
    let analysed = Analysed::new(&switch_image()).await;
    let first = function(
        &analysed,
        DisassembleFunctionRequest {
            page_size: 2,
            ..function_of(&analysed.input, &runtime(START))
        },
    )
    .await
    .unwrap();

    let other = function(
        &analysed,
        DisassembleFunctionRequest {
            page_token: first.next_page_token.clone(),
            ..function_of(&analysed.input, &runtime(DISPATCH))
        },
    )
    .await;
    let other_view = range(
        &analysed,
        DisassembleRangeRequest {
            page_token: first.next_page_token,
            ..range_of(&analysed.input, START, DEFAULT)
        },
    )
    .await;

    assert_eq!(code_of(other), ErrorCode::Aborted);
    assert_eq!(code_of(other_view), ErrorCode::Aborted);
}

#[tokio::test]
async fn a_range_shows_every_instruction_with_a_byte_in_it() {
    let analysed = Analysed::new(&switch_image()).await;
    let function = code(&analysed, START).await;

    // From inside the dispatch to the first byte of the second case.
    let response = range(
        &analysed,
        range_of(&analysed.input, DISPATCH + 1, SECOND_CASE),
    )
    .await
    .unwrap();

    assert_eq!(response.function.as_option(), None);
    let shown = addresses(&response);
    assert_eq!(shown.first(), Some(&DISPATCH));
    assert_eq!(shown.last(), Some(&SECOND_CASE));
    // The bytes between the dispatch and the first case are data no function holds, read as what they decode to.
    let filler = line(&response, DISPATCH + 7);
    assert_eq!(filler.block.functions.len(), 0);
    assert_eq!(filler.instruction.bytes, [0xcc]);
    for address in [DISPATCH, FIRST_CASE, FIRST_CASE + 5, SECOND_CASE] {
        assert_eq!(
            line(&response, address).instruction,
            line(&function, address).instruction
        );
    }

    let mut walked = Vec::new();
    let mut page_token = String::new();
    loop {
        let page = range(
            &analysed,
            DisassembleRangeRequest {
                page_size: 4,
                page_token,
                ..range_of(&analysed.input, DISPATCH + 1, SECOND_CASE)
            },
        )
        .await
        .unwrap();
        walked.extend(page.lines);
        if page.next_page_token.is_empty() {
            break;
        }
        page_token = page.next_page_token;
    }
    assert_eq!(walked, response.lines);
}

#[tokio::test]
async fn a_block_two_functions_share_names_both() {
    let analysed = Analysed::new(&shared_tail_image()).await;

    let response = code(&analysed, FIRST_OF_TWO).await;
    let tail = code(&analysed, SHARED_TAIL).await;

    assert_eq!(response.function.entry, FIRST_OF_TWO);
    let holders: Vec<u64> = line(&response, SHARED_TAIL)
        .block
        .functions
        .iter()
        .map(|holder| holder.entry)
        .collect();
    assert_eq!(holders, [FIRST_OF_TWO, SECOND_OF_TWO]);
    // The tail is no entry: the highest holder below it answers, and both are named.
    assert_eq!(tail.function.entry, SECOND_OF_TWO);
    assert_eq!(tail.containing_functions, [FIRST_OF_TWO, SECOND_OF_TWO]);
}

#[tokio::test]
async fn a_line_carries_strings_names_comments_and_the_name_of_its_destination() {
    let analysed = Analysed::new(&string_image()).await;
    let who = human("cli", "alice");
    let element = |address| ElementRef {
        input: analysed.input.clone(),
        stage: ImageStage::IMAGE_STAGE_RUNTIME_IMAGE.into(),
        address,
        ..Default::default()
    };
    analysed
        .harness
        .annotation(&who)
        .rename_function(RenameFunctionRequest {
            element: element(STRING_CALLEE).into(),
            new_name: "draw".to_owned(),
            ..Default::default()
        })
        .await
        .unwrap();
    analysed
        .harness
        .annotation(&who)
        .comment_address(CommentAddressRequest {
            element: element(START).into(),
            text: "loads the renderer".to_owned(),
            ..Default::default()
        })
        .await
        .unwrap();
    analysed.analyse(None).await;

    let response = code(&analysed, START).await;
    let callee = code(&analysed, STRING_CALLEE).await;

    let push = line(&response, START);
    assert_eq!(push.comments.len(), 1);
    assert_eq!(push.comments[0].text, "loads the renderer");
    assert_ne!(push.comments[0].claim_id, "");
    let text: Vec<_> = push
        .references
        .iter()
        .filter(|reference| reference.destination.address == TEXT_STRING)
        .flat_map(|reference| reference.strings.iter().map(|string| string.text.as_str()))
        .collect();
    assert_eq!(text, ["renderer"]);
    let call = line(&response, START + 5);
    assert_eq!(call.references[0].destination.address, STRING_CALLEE);
    assert_eq!(call.references[0].destination_names[0].name, "draw");
    assert_eq!(line(&callee, STRING_CALLEE).names[0].name, "draw");
    assert_eq!(callee.function.names[0].name, "draw");
}

#[tokio::test]
async fn a_call_through_a_slot_and_a_call_of_a_thunk_name_the_import() {
    let analysed = Analysed::new(&import_thunk_image()).await;

    let response = code(&analysed, START).await;

    let imports = |address| {
        line(&response, address)
            .references
            .iter()
            .filter_map(|reference| reference.import.clone())
            .collect::<Vec<_>>()
    };
    // The direct call reaches a thunk of the named import, the other reads the slot of an ordinal.
    assert_eq!(imports(START), ["KERNEL32.dll!ExitProcess"]);
    assert_eq!(imports(START + 5), ["KERNEL32.dll!#7"]);
}

#[tokio::test]
async fn a_claimed_coverage_replaces_the_blocks_and_a_contested_one_says_where() {
    let analysed = Analysed::new(&switch_image()).await;
    let claim = analysed
        .decide(runtime(START), boundaries(runtime(START), 5))
        .await;
    analysed.analyse(None).await;

    let claimed = code(&analysed, START).await;

    assert_eq!(addresses(&claimed), [START, START + 3]);
    assert_eq!(
        claimed.function.coverage.as_known(),
        Some(RowSupport::ROW_SUPPORT_CLAIM)
    );
    let holder = &line(&claimed, START).block.functions[0];
    assert_eq!(
        holder.support.as_known(),
        Some(RowSupport::ROW_SUPPORT_CLAIM)
    );
    assert_eq!(holder.claim_ids, [claim]);

    analysed
        .decide_as(
            &human("cli", "bob"),
            runtime(START),
            boundaries(runtime(START), 12),
        )
        .await;
    analysed.analyse(None).await;

    let contested = code(&analysed, START).await;

    assert_eq!(
        contested.function.coverage.as_known(),
        Some(RowSupport::ROW_SUPPORT_CONTESTED)
    );
    // Every body and the report hold the first block; the switch cases are the report's alone.
    let support = |address| {
        line(&contested, address).block.functions[0]
            .support
            .as_known()
    };
    assert_eq!(support(START), Some(RowSupport::ROW_SUPPORT_CLAIM));
    assert_eq!(support(FIRST_CASE), Some(RowSupport::ROW_SUPPORT_CONTESTED));
    assert_eq!(addresses(&contested).last(), Some(&DEFAULT));
}

#[tokio::test]
async fn a_decision_on_a_case_is_shown_with_its_support() {
    let analysed = Analysed::new(&switch_image()).await;
    analysed
        .decide(
            runtime(DISPATCH),
            switch_targets(vec![runtime(DEFAULT)], SetExtent::SET_EXTENT_OPEN),
        )
        .await;
    analysed
        .decide(
            runtime(DISPATCH),
            cross_reference(
                CrossReferenceKind::CROSS_REFERENCE_KIND_JUMP,
                runtime(SECOND_CASE),
                ReferenceMembership::REFERENCE_MEMBERSHIP_EXCLUDED,
            ),
        )
        .await;
    analysed.analyse(None).await;

    let response = code(&analysed, START).await;

    let support = |destination| {
        line(&response, DISPATCH)
            .references
            .iter()
            .find(|reference| reference.destination.address == destination)
            .map(|reference| reference.relations[0].support.as_known().unwrap())
    };
    assert_eq!(support(DEFAULT), Some(RowSupport::ROW_SUPPORT_CLAIM));
    assert_eq!(
        support(SECOND_CASE),
        Some(RowSupport::ROW_SUPPORT_EXCLUDED_BY_CLAIM)
    );
    let excluded = line(&response, SECOND_CASE)
        .block
        .sources
        .iter()
        .find(|source| source.source == DISPATCH)
        .unwrap();
    assert_eq!(
        excluded.support.as_known(),
        Some(RowSupport::ROW_SUPPORT_EXCLUDED_BY_CLAIM)
    );
}

#[tokio::test]
async fn each_address_without_a_function_is_refused_by_its_cause() {
    // The section holds more memory than the file gives it, so it has addresses without bytes.
    let mut image = switch_image();
    image[VIRTUAL_SIZE].copy_from_slice(&0x1000_u32.to_le_bytes());
    let analysed = Analysed::new(&image).await;

    let cases = [
        (
            runtime(0x0050_0000),
            ErrorCode::NotFound,
            "outside the image",
        ),
        (runtime(START + 0x800), ErrorCode::NotFound, "holds no byte"),
        (runtime(START + 0x60), ErrorCode::NotFound, "no function"),
        (
            StagedAddress {
                stage: ImageStage::IMAGE_STAGE_FILE_IMAGE.into(),
                address: 0x10_0000,
                ..Default::default()
            },
            ErrorCode::InvalidArgument,
            "mapped nowhere",
        ),
    ];
    for (address, code, cause) in cases {
        let refused = function(&analysed, function_of(&analysed.input, &address))
            .await
            .unwrap_err();

        assert_eq!(refused.code, code, "{refused:?}");
        let message = refused.message.unwrap_or_default();
        assert!(message.contains(cause), "{message}");
    }
}

#[tokio::test]
async fn a_range_reversed_without_a_byte_or_without_an_end_is_refused() {
    let analysed = Analysed::new(&switch_image()).await;

    let reversed = range(&analysed, range_of(&analysed.input, DEFAULT, START)).await;
    let empty = range(
        &analysed,
        range_of(&analysed.input, 0x0050_0000, 0x0050_0010),
    )
    .await;
    let without_last = range(
        &analysed,
        DisassembleRangeRequest {
            last: MessageField::default(),
            ..range_of(&analysed.input, START, DEFAULT)
        },
    )
    .await;

    assert_eq!(code_of(reversed), ErrorCode::InvalidArgument);
    assert_eq!(code_of(empty), ErrorCode::NotFound);
    assert_eq!(code_of(without_last), ErrorCode::InvalidArgument);
}

#[tokio::test]
async fn a_view_without_a_stored_report_is_refused_as_the_queries_are() {
    let analysed = Analysed::new(&switch_image()).await;
    let request = DisassembleFunctionRequest {
        entry_points: vec![FIRST_CASE],
        ..function_of(&analysed.input, &runtime(START))
    };

    let refused = function(&analysed, request).await;

    assert_eq!(code_of(refused), ErrorCode::FailedPrecondition);
}

/// A branch into an instruction, as a false byte after it makes: `je` over a `push` whose immediate holds code.
///
/// ```text
/// 401000 je   401003
/// 401002 push e8c3c033   one stream, to 401009
/// 401003 xor  eax, eax   the other, to 401006
/// 401005 ret
/// 401007 xor  eax, eax
/// 401009 ret
/// ```
fn overlapping_image() -> Vec<u8> {
    let mut code = vec![0xcc; 0x40];
    code[..10].copy_from_slice(&[0x74, 0x01, 0x68, 0x33, 0xc0, 0xc3, 0xe8, 0x33, 0xc0, 0xc3]);
    small_image_with_code(&code)
}

/// The text of each line by its address.
fn texts(response: &CodeResponse) -> Vec<(u64, Vec<u8>)> {
    response
        .lines
        .iter()
        .map(|line| (line.instruction.address, line.instruction.bytes.clone()))
        .collect()
}

/// Each line of `part` stands in `whole` with the same bytes.
fn assert_keeps_every_line(whole: &CodeResponse, part: &CodeResponse) {
    let kept = texts(whole);
    for line in texts(part) {
        assert!(kept.contains(&line), "{line:x?} is lost from {kept:x?}");
    }
}

#[tokio::test]
async fn overlapping_blocks_keep_every_instruction_of_each_and_invent_none() {
    let analysed = Analysed::new(&overlapping_image()).await;

    let response = code(&analysed, START).await;

    assert_eq!(
        addresses(&response),
        [START, START + 2, START + 3, START + 5, START + 7, START + 9]
    );
    assert_eq!(
        walk_function(&analysed, START, 1, None).await,
        response.lines
    );
    assert_eq!(
        walk_function(&analysed, START, 2, None).await,
        response.lines
    );
    let ranged = range(&analysed, range_of(&analysed.input, START, START + 9))
        .await
        .unwrap();
    assert_eq!(addresses(&ranged), addresses(&response));
}

#[tokio::test]
async fn a_claimed_coverage_keeps_the_blocks_it_covers_over_the_table_between_them() {
    let analysed = Analysed::new(&switch_image()).await;
    let reported = code(&analysed, START).await;
    // One range over the whole function and its table, as a user gives a start and a length.
    analysed
        .decide(runtime(START), boundaries(runtime(START), TABLE_END))
        .await;
    analysed.analyse(None).await;

    let claimed = code(&analysed, START).await;

    assert_keeps_every_line(&claimed, &reported);
    for header in reported.lines.iter().filter(|line| line.block.is_set()) {
        let address = header.instruction.address;
        let kept = line(&claimed, address);
        assert!(kept.block.is_set(), "{address:#x} lost its header");
        assert_eq!(kept.block.sources, header.block.sources, "{address:#x}");
    }
    // The bytes the claim gives and no block holds are shown too.
    assert!(addresses(&claimed).len() > addresses(&reported).len());
    // More than one default page: the pages of three lines equal those of a thousand.
    let whole = walk_function(&analysed, START, 1000, None).await;
    assert_eq!(walk_function(&analysed, START, 3, None).await, whole);
    assert!(whole.starts_with(&claimed.lines));
}

/// The range of the switch image from its start to the destination of its guard.
async fn up_to_the_default(analysed: &Analysed) -> CodeResponse {
    range(analysed, range_of(&analysed.input, START, DEFAULT))
        .await
        .unwrap()
}

#[tokio::test]
async fn a_range_reads_the_instructions_of_its_function_with_a_claim_and_without_one() {
    let analysed = Analysed::new(&switch_image()).await;
    let function = code(&analysed, START).await;
    assert_keeps_every_line(&up_to_the_default(&analysed).await, &function);

    // A function claimed to start inside the comparison, whose decode reads over the guard after it.
    analysed
        .decide(runtime(START + 1), boundaries(runtime(START + 1), 4))
        .await;
    analysed.analyse(None).await;

    let claimed = up_to_the_default(&analysed).await;

    assert_keeps_every_line(&claimed, &function);
    assert!(addresses(&claimed).contains(&(START + 1)), "{claimed:?}");
    assert_keeps_every_line(&code(&analysed, START).await, &function);
    // The claim adds its own stream: its first line is held by it alone.
    let holders: Vec<u64> = line(&claimed, START + 1)
        .block
        .functions
        .iter()
        .map(|holder| holder.entry)
        .collect();
    assert_eq!(holders, [START + 1]);
}

#[tokio::test]
async fn a_name_and_a_comment_inside_an_instruction_or_after_it_are_shown_with_their_address() {
    let analysed = Analysed::new(&switch_image()).await;
    let who = human("cli", "alice");
    let element = |address| ElementRef {
        input: analysed.input.clone(),
        stage: ImageStage::IMAGE_STAGE_RUNTIME_IMAGE.into(),
        address,
        ..Default::default()
    };
    // Inside the dispatch, and on the filler between it and the first case.
    for (address, text) in [(DISPATCH + 2, "inside"), (DISPATCH + 9, "between")] {
        analysed
            .harness
            .annotation(&who)
            .comment_address(CommentAddressRequest {
                element: element(address).into(),
                text: text.to_owned(),
                ..Default::default()
            })
            .await
            .unwrap();
    }
    analysed
        .harness
        .annotation(&who)
        .rename_function(RenameFunctionRequest {
            element: element(FIRST_CASE + 1).into(),
            new_name: "middle".to_owned(),
            ..Default::default()
        })
        .await
        .unwrap();
    analysed.analyse(None).await;

    let response = code(&analysed, START).await;

    let comments: Vec<_> = line(&response, DISPATCH)
        .comments
        .iter()
        .map(|comment| (comment.address, comment.text.as_str()))
        .collect();
    assert_eq!(
        comments,
        [(DISPATCH + 2, "inside"), (DISPATCH + 9, "between")]
    );
    let names: Vec<_> = line(&response, FIRST_CASE)
        .names
        .iter()
        .map(|name| (name.address, name.name.as_str()))
        .collect();
    assert_eq!(names, [(Some(FIRST_CASE + 1), "middle")]);
}

/// Where the code nothing reaches stands in [`unreached_image`].
const UNREACHED: u64 = START + 0x20;

/// A function that returns at once, then instructions that run into the filler and that nothing reaches.
///
/// ```text
/// 401020 cmp eax, 0
/// 401023 add edx, 1
/// 401026 inc eax
/// ```
fn unreached_image() -> Vec<u8> {
    let mut code = vec![0xcc; 0x40];
    code[0] = 0xc3;
    code[0x20..0x27].copy_from_slice(&[0x83, 0xf8, 0x00, 0x83, 0xc2, 0x01, 0x40]);
    small_image_with_code(&code)
}

#[tokio::test]
async fn a_claim_that_starts_between_blocks_removes_no_line_of_another_one() {
    let analysed = Analysed::new(&unreached_image()).await;
    // One function a user states where the analysis found none, and one an agent states a byte further.
    analysed
        .decide(runtime(UNREACHED), boundaries(runtime(UNREACHED), 7))
        .await;
    analysed
        .decide_as(
            &human("cli", "bob"),
            runtime(UNREACHED + 1),
            boundaries(runtime(UNREACHED + 1), 6),
        )
        .await;
    analysed.analyse(None).await;

    let stated = code(&analysed, UNREACHED).await;
    let ranged = range(
        &analysed,
        range_of(&analysed.input, UNREACHED, UNREACHED + 6),
    )
    .await
    .unwrap();
    let from_inside = range(
        &analysed,
        range_of(&analysed.input, UNREACHED + 1, UNREACHED + 6),
    )
    .await
    .unwrap();

    assert_eq!(
        addresses(&stated),
        [UNREACHED, UNREACHED + 3, UNREACHED + 6]
    );
    assert_keeps_every_line(&ranged, &stated);
    assert_keeps_every_line(&from_inside, &stated);
    assert!(addresses(&ranged).contains(&(UNREACHED + 1)), "{ranged:?}");
}

#[tokio::test]
async fn a_comment_inside_the_outer_of_two_overlapping_instructions_is_shown() {
    let analysed = Analysed::new(&overlapping_image()).await;
    analysed
        .harness
        .annotation(&human("cli", "alice"))
        .comment_address(CommentAddressRequest {
            element: ElementRef {
                input: analysed.input.clone(),
                stage: ImageStage::IMAGE_STAGE_RUNTIME_IMAGE.into(),
                address: START + 6,
                ..Default::default()
            }
            .into(),
            text: "past the inner stream".to_owned(),
            ..Default::default()
        })
        .await
        .unwrap();
    analysed.analyse(None).await;

    let response = code(&analysed, START).await;

    let shown: Vec<_> = response
        .lines
        .iter()
        .flat_map(|line| {
            line.comments
                .iter()
                .map(|comment| (line.instruction.address, comment.address))
        })
        .collect();
    assert_eq!(shown, [(START + 2, START + 6)]);
}
