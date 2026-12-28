//! The listing a person reads of the answers that show code.

use precision_command_line::{ListedPage, Listing};
use precision_contract::precision::analysis::v1::{DisassembleLinearResponse, InstructionLine};
use precision_contract::precision::annotation::v1::{CrossReferenceKind, SourceClass};
use precision_contract::precision::location::v1::{ImageStage, StagedAddress};
use precision_contract::precision::pagination::v1::PageRefusal;
use precision_contract::precision::query::v1::{
    CodeBlock, CodeComment, CodeLine, CodeReference, CodeResponse, CodeSource, CodeString,
    ContainingFunction, Function, FunctionName, FunctionNameRole, ReferenceKind, RelationSupport,
    RowSupport,
};

const FIRST_PAGE: ListedPage = ListedPage {
    header: true,
    next_token: false,
};

fn instruction(address: u64, bytes: &[u8], text: &str) -> InstructionLine {
    InstructionLine {
        address,
        bytes: bytes.to_vec(),
        text: text.to_owned(),
        ..Default::default()
    }
}

fn runtime(address: u64) -> StagedAddress {
    StagedAddress {
        stage: ImageStage::IMAGE_STAGE_RUNTIME_IMAGE.into(),
        address,
        ..Default::default()
    }
}

fn holder(entry: u64, support: RowSupport) -> ContainingFunction {
    ContainingFunction {
        entry,
        support: support.into(),
        ..Default::default()
    }
}

fn relation(relation: CrossReferenceKind, support: RowSupport) -> RelationSupport {
    RelationSupport {
        relation: relation.into(),
        support: support.into(),
        ..Default::default()
    }
}

fn shown(command: &str, answer: &impl serde::Serialize, page: ListedPage) -> Vec<String> {
    Listing::of(command, &serde_json::to_string(answer).unwrap(), page)
        .unwrap()
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// Two instructions of a function: a push under a shared block, its names and comments, then an excluded call.
fn described_function() -> CodeResponse {
    CodeResponse {
        function: Function {
            entry: 0x0040_1000,
            block_count: Some(2),
            names: vec![FunctionName {
                name: "load".to_owned(),
                role: FunctionNameRole::FUNCTION_NAME_ROLE_PRIMARY.into(),
                ..Default::default()
            }],
            ..Default::default()
        }
        .into(),
        containing_functions: vec![0x0040_1000],
        lines: vec![
            CodeLine {
                instruction: instruction(0x0040_1000, &[0x68, 0x40, 0x10, 0x40, 0], "push 401040h")
                    .into(),
                block: CodeBlock {
                    functions: vec![
                        holder(0x0040_1000, RowSupport::ROW_SUPPORT_REPORT_CANDIDATE),
                        holder(0x0040_2000, RowSupport::ROW_SUPPORT_CONTESTED),
                    ],
                    sources: vec![CodeSource {
                        source: 0x0040_1020,
                        kind: ReferenceKind::REFERENCE_KIND_SWITCH_CASE.into(),
                        support: RowSupport::ROW_SUPPORT_CLAIM.into(),
                        cases: vec![0, 3],
                        ..Default::default()
                    }],
                    ..Default::default()
                }
                .into(),
                names: vec![
                    FunctionName {
                        name: "start".to_owned(),
                        address: Some(0x0040_1000),
                        ..Default::default()
                    },
                    FunctionName {
                        name: "operand".to_owned(),
                        address: Some(0x0040_1001),
                        ..Default::default()
                    },
                ],
                comments: vec![
                    CodeComment {
                        text: "the renderer is loaded".to_owned(),
                        source: SourceClass::SOURCE_CLASS_LLM_DECISION.into(),
                        address: 0x0040_1000,
                        ..Default::default()
                    },
                    CodeComment {
                        text: "inside the push".to_owned(),
                        source: SourceClass::SOURCE_CLASS_HUMAN_DECISION.into(),
                        address: 0x0040_1002,
                        ..Default::default()
                    },
                ],
                references: vec![CodeReference {
                    destination: runtime(0x0040_1040).into(),
                    kind: ReferenceKind::REFERENCE_KIND_DATA_IMMEDIATE.into(),
                    strings: vec![CodeString {
                        text: "texture renderer".to_owned(),
                        ..Default::default()
                    }],
                    ..Default::default()
                }],
                ..Default::default()
            },
            CodeLine {
                instruction: instruction(0x0040_1005, &[0xff, 0xd0], "call eax").into(),
                references: vec![CodeReference {
                    destination: runtime(0x0040_3000).into(),
                    kind: ReferenceKind::REFERENCE_KIND_CALL.into(),
                    relations: vec![relation(
                        CrossReferenceKind::CROSS_REFERENCE_KIND_CALL,
                        RowSupport::ROW_SUPPORT_EXCLUDED_BY_CLAIM,
                    )],
                    import: Some("KERNEL32.dll!Sleep".to_owned()),
                    ..Default::default()
                }],
                ..Default::default()
            },
        ],
        ..Default::default()
    }
}

#[test]
fn a_function_lists_its_names_blocks_comments_and_what_each_instruction_refers_to() {
    let response = described_function();

    let lines = shown("disassemble-function", &response, FIRST_PAGE);

    assert_eq!(
        lines,
        [
            "; function 0x00401000, report candidate, blocks of the report: 2",
            "; name: load",
            ";",
            "; block 0x00401000, from 0x00401020 (case 0, 3, claimed); shared with 0x00402000 (contested)",
            "start:",
            "; at 0x00401001: operand",
            "; the renderer is loaded [llm]",
            "; at 0x00401002: inside the push",
            "00401000  68 40 10 40 00           push    401040h                    ; \"texture renderer\"",
            "00401005  ff d0                    call    eax                        ; 0x00403000 KERNEL32.dll!Sleep [call excluded by claim]",
        ]
    );
}

#[test]
fn a_switch_lists_each_destination_with_its_cases_and_a_page_names_what_it_could_not_hold() {
    let destination = |address, cases: &[u32]| CodeReference {
        destination: runtime(address).into(),
        kind: ReferenceKind::REFERENCE_KIND_SWITCH_CASE.into(),
        cases: cases.to_vec(),
        ..Default::default()
    };
    let response = CodeResponse {
        lines: vec![CodeLine {
            instruction: instruction(0x0040_1005, &[0xff, 0x24], "jmp [eax*4]").into(),
            block: CodeBlock::default().into(),
            references: vec![
                destination(0x0040_1020, &[0, 2]),
                destination(0x0040_1030, &[1]),
            ],
            ..Default::default()
        }],
        refusals: vec![PageRefusal {
            item_id: "4198405".to_owned(),
            bound: "api-response-size".to_owned(),
            limit: 10,
            attempted: 20,
            ..Default::default()
        }],
        next_page_token: "ab".to_owned(),
        ..Default::default()
    };
    let later = ListedPage {
        header: true,
        next_token: true,
    };

    let lines = shown("disassemble-range", &response, later);

    assert_eq!(
        lines,
        [
            ";",
            "; block 0x00401005; in no function",
            "00401005  ff 24                    jmp     [eax*4]                    ; switch: 0x00401020 (case 0, 2), 0x00401030 (case 1)",
            "; 0x00401005 is not shown: api-response-size allows 10 bytes and it needs 20",
            "; next page: --page-token ab",
        ]
    );
}

#[test]
fn a_linear_listing_states_its_section_once() {
    let response = DisassembleLinearResponse {
        start_address: 0x0040_1000,
        byte_count: 512,
        lines: vec![instruction(0x0040_1000, &[0x55], "push ebp")],
        ..Default::default()
    };
    let following = ListedPage {
        header: false,
        next_token: false,
    };

    assert_eq!(
        shown("disassemble-linear", &response, FIRST_PAGE),
        [
            "; linear disassembly of 512 bytes from 0x00401000",
            "00401000  55                       push    ebp",
        ]
    );
    assert_eq!(
        shown("disassemble-linear", &response, following),
        ["00401000  55                       push    ebp"]
    );
}

#[test]
fn another_command_has_no_listing_and_an_answer_that_is_not_code_is_refused() {
    assert_eq!(Listing::of("sections", "{}", FIRST_PAGE).unwrap(), None);
    assert!(Listing::of("disassemble-function", "not json", FIRST_PAGE).is_err());
}

/// A line of one instruction with `references`, at the start of the small range.
fn referring(references: Vec<CodeReference>) -> CodeLine {
    CodeLine {
        instruction: instruction(0x0040_1000, &[0xff, 0xd0], "call eax").into(),
        references,
        ..Default::default()
    }
}

#[test]
fn text_of_the_program_and_of_its_users_neither_forges_a_row_nor_hides_or_reorders_one() {
    let forged = "Sleep\n006de9d3  90                       nop\u{1b}[8m";
    let response = CodeResponse {
        function: Function {
            entry: 0x0040_1000,
            import: Some(forged.to_owned()),
            names: vec![FunctionName {
                name: "\u{202e}eman".to_owned(),
                ..Default::default()
            }],
            ..Default::default()
        }
        .into(),
        lines: vec![CodeLine {
            names: vec![FunctionName {
                name: "a\u{200b}b".to_owned(),
                address: Some(0x0040_1000),
                ..Default::default()
            }],
            comments: vec![CodeComment {
                text: "read\u{2066}me".to_owned(),
                source: SourceClass::SOURCE_CLASS_HUMAN_DECISION.into(),
                address: 0x0040_1000,
                ..Default::default()
            }],
            ..referring(vec![CodeReference {
                destination: runtime(0x0040_3000).into(),
                destination_names: vec![FunctionName {
                    name: "x\u{2028}y".to_owned(),
                    ..Default::default()
                }],
                import: Some(forged.to_owned()),
                strings: vec![CodeString {
                    text: "\u{1b}]0;title\u{7}".to_owned(),
                    ..Default::default()
                }],
                ..Default::default()
            }])
        }],
        ..Default::default()
    };

    let answer = serde_json::to_string(&response).unwrap();
    let listing = Listing::of("disassemble-function", &answer, FIRST_PAGE)
        .unwrap()
        .unwrap();

    let escaped = "Sleep⟨U+000A⟩006de9d3  90                       nop⟨U+001B⟩[8m";
    assert!(
        listing.contains(&format!("; thunk of {escaped}")),
        "{listing}"
    );
    assert!(listing.contains("; name: ⟨U+202E⟩eman"), "{listing}");
    assert!(listing.contains("a⟨U+200B⟩b:"), "{listing}");
    assert!(listing.contains("; read⟨U+2066⟩me"), "{listing}");
    assert!(listing.contains("x⟨U+2028⟩y"), "{listing}");
    assert!(
        listing.contains("\"⟨U+001B⟩]0;title⟨U+0007⟩\""),
        "{listing}"
    );
    assert!(
        listing
            .chars()
            .all(|character| character == '\n' || !character.is_control()),
        "{listing:?}"
    );
    assert!(
        listing.lines().all(|row| !row.starts_with("006de9d3")),
        "{listing}"
    );
}

#[test]
fn a_range_marks_each_claimed_holder_and_an_address_of_the_file_as_such() {
    let response = CodeResponse {
        lines: vec![CodeLine {
            block: CodeBlock {
                functions: vec![
                    holder(0x0040_1000, RowSupport::ROW_SUPPORT_REPORT_CANDIDATE),
                    holder(0x0040_1004, RowSupport::ROW_SUPPORT_CLAIM),
                ],
                ..Default::default()
            }
            .into(),
            ..referring(vec![CodeReference {
                destination: StagedAddress {
                    stage: ImageStage::IMAGE_STAGE_FILE_IMAGE.into(),
                    address: 0x0045_0000,
                    ..Default::default()
                }
                .into(),
                relations: vec![relation(
                    CrossReferenceKind::CROSS_REFERENCE_KIND_DATA,
                    RowSupport::ROW_SUPPORT_CLAIM,
                )],
                ..Default::default()
            }])
        }],
        ..Default::default()
    };

    let lines = shown("disassemble-range", &response, FIRST_PAGE);

    assert_eq!(
        lines,
        [
            ";",
            "; block 0x00401000; in 0x00401000, 0x00401004 (claimed)",
            "00401000  ff d0                    call    eax                        ; file offset 0x00450000 [data claimed]",
        ]
    );
}

#[test]
fn no_name_of_a_destination_is_left_out() {
    let named = |name: &str, role: FunctionNameRole| FunctionName {
        name: name.to_owned(),
        role: role.into(),
        ..Default::default()
    };
    let response = CodeResponse {
        lines: vec![referring(vec![
            CodeReference {
                destination: runtime(0x0040_1020).into(),
                kind: ReferenceKind::REFERENCE_KIND_SWITCH_CASE.into(),
                destination_names: vec![named(
                    "first",
                    FunctionNameRole::FUNCTION_NAME_ROLE_PRIMARY,
                )],
                cases: vec![0],
                ..Default::default()
            },
            CodeReference {
                destination: runtime(0x0040_2000).into(),
                destination_names: vec![named("other", FunctionNameRole::FUNCTION_NAME_ROLE_ALIAS)],
                ..Default::default()
            },
        ])],
        ..Default::default()
    };

    let lines = shown("disassemble-range", &response, FIRST_PAGE);

    assert_eq!(
        lines,
        [
            "00401000  ff d0                    call    eax                        ; 0x00402000 other (alias), switch: 0x00401020 (case 0) first",
        ]
    );
}

#[test]
fn each_source_of_a_comment_has_its_own_word() {
    let classes = [
        SourceClass::SOURCE_CLASS_HUMAN_DECISION,
        SourceClass::SOURCE_CLASS_LLM_DECISION,
        SourceClass::SOURCE_CLASS_DEBUG_INFORMATION,
        SourceClass::SOURCE_CLASS_IMPORTED_SOURCE,
        SourceClass::SOURCE_CLASS_TYPE_LIBRARY,
        SourceClass::SOURCE_CLASS_LIBRARY_SIGNATURE,
        SourceClass::SOURCE_CLASS_FOREIGN_IMPORT,
        SourceClass::SOURCE_CLASS_DYNAMIC_OBSERVATION,
        SourceClass::SOURCE_CLASS_BINARY_DERIVED_PROOF,
        SourceClass::SOURCE_CLASS_ANALYSIS_HEURISTIC,
        SourceClass::SOURCE_CLASS_LLM_SUGGESTION,
    ];
    let response = CodeResponse {
        lines: vec![CodeLine {
            comments: classes
                .iter()
                .map(|&source| CodeComment {
                    text: "c".to_owned(),
                    source: source.into(),
                    address: 0x0040_1000,
                    ..Default::default()
                })
                .collect(),
            ..referring(Vec::new())
        }],
        ..Default::default()
    };

    let lines = shown("disassemble-range", &response, FIRST_PAGE);

    let words: std::collections::BTreeSet<&String> = lines[..classes.len()].iter().collect();
    assert_eq!(words.len(), classes.len(), "{lines:?}");
}

#[test]
fn an_empty_last_page_says_that_the_code_ends_there() {
    let after = ListedPage {
        header: true,
        next_token: true,
    };

    assert_eq!(
        shown("disassemble-range", &CodeResponse::default(), after),
        ["; the code ends here"]
    );
    let section = DisassembleLinearResponse::default();
    let following = ListedPage {
        header: false,
        next_token: false,
    };
    assert_eq!(
        shown("disassemble-linear", &section, following),
        ["; the code ends here"]
    );
}
