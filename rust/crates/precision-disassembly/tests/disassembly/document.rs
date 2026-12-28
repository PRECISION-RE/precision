//! The disassembly document: the text of the lines and the semantic tokens of their pieces.

use precision_binary_model::VirtualAddress;
use precision_decoder::{DecodeError, OperandKind};
use precision_disassembly::{
    DisassemblyDocument, InstructionLine, SemanticToken, SweepEntry, TokenType,
};
use precision_pass_host::PassBudget;
use precision_resource_bounds::ResourceBounds;

use crate::support::{BASE, context, document, instruction};

fn entry(offset: u64, length: u8, mnemonic: &str, operands: &[(OperandKind, &str)]) -> SweepEntry {
    SweepEntry::Instruction {
        address: VirtualAddress::new(BASE + offset),
        instruction: Box::new(instruction(length, mnemonic, operands)),
    }
}

fn invalid(offset: u64, byte: u8) -> SweepEntry {
    SweepEntry::Invalid {
        address: VirtualAddress::new(BASE + offset),
        byte,
        error: DecodeError::Invalid,
    }
}

fn token(line: u32, start: u32, length: u32, token_type: TokenType) -> SemanticToken {
    SemanticToken {
        line,
        start,
        length,
        token_type: token_type.index(),
        modifiers: 0,
    }
}

fn sample() -> DisassemblyDocument {
    document(&[
        entry(
            0,
            3,
            "mov",
            &[
                (OperandKind::Register, "eax"),
                (OperandKind::Memory, "[ebp+8]"),
            ],
        ),
        invalid(3, 0xF1),
        entry(4, 1, "ret", &[]),
        entry(5, 5, "call", &[(OperandKind::BranchTarget, "0x401200")]),
    ])
}

#[test]
fn a_line_reads_the_address_the_mnemonic_and_the_operands() {
    assert_eq!(
        sample().lines(),
        [
            "00401000  mov eax, [ebp+8]",
            "00401003  db 0xf1",
            "00401004  ret",
            "00401005  call 0x401200",
        ]
    );
}

#[test]
fn the_text_joins_the_lines_with_line_feeds() {
    assert_eq!(
        sample().text(),
        "00401000  mov eax, [ebp+8]\n00401003  db 0xf1\n00401004  ret\n00401005  call 0x401200"
    );
}

#[test]
fn each_piece_of_a_line_is_a_token_of_its_kind_at_its_column() {
    let document = sample();

    assert_eq!(
        document.tokens(),
        [
            token(0, 0, 8, TokenType::Address),
            token(0, 10, 3, TokenType::Mnemonic),
            token(0, 14, 3, TokenType::Register),
            token(0, 19, 7, TokenType::Memory),
            token(1, 0, 8, TokenType::Address),
            token(1, 10, 7, TokenType::Invalid),
            token(2, 0, 8, TokenType::Address),
            token(2, 10, 3, TokenType::Mnemonic),
            token(3, 0, 8, TokenType::Address),
            token(3, 10, 4, TokenType::Mnemonic),
            token(3, 15, 8, TokenType::BranchTarget),
        ]
    );
}

#[test]
fn the_relative_tokens_are_the_five_integers_of_each_token() {
    let document = sample();
    let relative = document.relative_tokens();

    assert_eq!(
        relative,
        [
            0, 0, 8, 0, 0, // address of line 0
            0, 10, 3, 1, 0, // mov
            0, 4, 3, 2, 0, // eax
            0, 5, 7, 4, 0, // [ebp+8]
            1, 0, 8, 0, 0, // address of line 1
            0, 10, 7, 6, 0, // db 0xf1
            1, 0, 8, 0, 0, // address of line 2
            0, 10, 3, 1, 0, // ret
            1, 0, 8, 0, 0, // address of line 3
            0, 10, 4, 1, 0, // call
            0, 5, 8, 5, 0, // 0x401200
        ]
    );
}

#[test]
fn a_column_counts_utf16_code_units() {
    // U+1F600 is two UTF-16 code units and four UTF-8 bytes; U+00E9 is one and two.
    let document = document(&[entry(
        0,
        2,
        "mov",
        &[
            (OperandKind::Immediate, "\u{1F600}"),
            (OperandKind::Immediate, "\u{00E9}"),
        ],
    )]);

    assert_eq!(
        document.tokens(),
        [
            token(0, 0, 8, TokenType::Address),
            token(0, 10, 3, TokenType::Mnemonic),
            token(0, 14, 2, TokenType::Immediate),
            token(0, 18, 1, TokenType::Immediate),
        ]
    );
}

#[test]
fn an_address_wider_than_eight_digits_keeps_all_its_digits() {
    let document = document(&[SweepEntry::Instruction {
        address: VirtualAddress::new(0x1_4000_0000),
        instruction: Box::new(instruction(1, "ret", &[])),
    }]);

    assert_eq!(document.lines(), ["140000000  ret"]);
    assert_eq!(document.tokens()[0].length, 9);
}

#[test]
fn no_entry_gives_an_empty_document() {
    let document = document(&[]);

    assert_eq!(document.lines().len(), 0);
    assert_eq!(document.text(), "");
    assert_eq!(document.relative_tokens(), [] as [u32; 0]);
}

#[test]
fn complete_text_and_tokens_share_the_existing_budget_at_exact_and_one_over() {
    use precision_pass_host::PassBudget;
    use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

    let entries = [entry(0, 1, "nop", &[])];
    let presentation_bytes = size_of::<String>()
        + 8
        + size_of::<SemanticToken>() * 2
        + 13
        + 13
        + size_of::<[u32; 5]>() * 2;
    let prior_payload = 7;
    let exact = u64::try_from(presentation_bytes + prior_payload).unwrap();
    for limit in [0, exact - 1, exact, exact + 1] {
        let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
        let context = context(bounds);
        let mut budget = PassBudget::new(&context);
        if limit == 0 {
            assert!(budget.charge_payload(prior_payload).is_err());
            continue;
        }
        budget.charge_payload(prior_payload).unwrap();
        match DisassemblyDocument::from_entries(&entries, &mut budget) {
            Ok(document) => {
                assert!(limit >= exact);
                assert_eq!(document.text(), "00401000  nop");
                assert_eq!(document.relative_tokens().len(), 10);
                assert_eq!(
                    precision_disassembly::decode_relative(document.relative_tokens()).unwrap(),
                    document.tokens()
                );
            }
            Err(precision_disassembly::DocumentError::Resource(
                precision_pass_host::PassStop::Bound(ResourceBoundError::LimitReached {
                    bound,
                    limit: found,
                    attempted,
                }),
            )) => {
                assert_eq!(bound, ResourceBound::PassMemory);
                assert_eq!(found, limit);
                assert!(attempted > limit);
                assert!(limit < exact);
            }
            Err(error) => panic!("unexpected refusal: {error}"),
        }
    }
}

#[test]
fn nested_operand_text_and_tokens_cannot_escape_the_document_budget() {
    use precision_pass_host::PassBudget;
    use precision_resource_bounds::ResourceBounds;

    let payload = "x".repeat(100);
    let entries = [entry(0, 1, "mov", &[(OperandKind::Immediate, &payload)])];
    let bounds = ResourceBounds::builder().pass_memory_bytes(200).build();
    let limited = context(bounds);
    assert!(DisassemblyDocument::from_entries(&entries, &mut PassBudget::new(&limited)).is_err());
    let bounds = ResourceBounds::builder().pass_memory_bytes(1000).build();
    let context = context(bounds);
    let document =
        DisassemblyDocument::from_entries(&entries, &mut PassBudget::new(&context)).unwrap();
    assert_eq!(document.lines(), [format!("00401000  mov {payload}")]);
    assert_eq!(document.tokens()[2].length, 100);
}

#[cfg(target_pointer_width = "64")]
#[test]
fn document_growth_preserves_the_typed_accounting_overflow() {
    use precision_pass_host::{PassBudget, PassStop};
    use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
    use std::error::Error;

    let bounds = ResourceBounds::builder()
        .pass_memory_bytes(u64::MAX)
        .build();
    let context = context(bounds);
    let mut budget = PassBudget::new(&context);
    budget.charge_payload(usize::MAX).unwrap();
    let refusal =
        DisassemblyDocument::from_entries(&[entry(0, 1, "nop", &[])], &mut budget).unwrap_err();
    let stop = refusal
        .source()
        .unwrap()
        .downcast_ref::<PassStop>()
        .unwrap();
    let resource = stop
        .source()
        .unwrap()
        .downcast_ref::<ResourceBoundError>()
        .unwrap();
    assert!(
        matches!(resource, ResourceBoundError::AccountingOverflow { bound: ResourceBound::PassMemory, current: u64::MAX, additional } if *additional == size_of::<String>() as u64)
    );
}

#[test]
fn a_line_of_a_document_is_the_address_two_spaces_and_the_instruction_line() {
    let entries = [
        entry(
            0,
            3,
            "mov",
            &[
                (OperandKind::Register, "eax"),
                (OperandKind::Memory, "[ebp+8]"),
            ],
        ),
        invalid(3, 0xF1),
    ];
    let bytes = [0x8b, 0x45, 0x08, 0xf1];
    let whole = document(&entries);
    let context = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&context);
    let mut offset = 0;
    for (number, one) in entries.iter().enumerate() {
        let line = InstructionLine::new(one, &bytes[offset..], &mut budget).unwrap();
        offset += usize::from(one.length());

        let prefix = format!("{:08x}  ", line.address().get());
        assert_eq!(whole.lines()[number], format!("{prefix}{}", line.text()));
        assert_eq!(
            line.bytes(),
            &bytes[offset - usize::from(one.length())..offset]
        );
        let column = u32::try_from(prefix.len()).unwrap();
        let shifted: Vec<_> = whole
            .tokens()
            .iter()
            .filter(|token| token.line == u32::try_from(number).unwrap() && token.start >= column)
            .map(|token| SemanticToken {
                line: 0,
                start: token.start - column,
                ..*token
            })
            .collect();
        assert_eq!(line.tokens(), shifted);
        assert_eq!(line.relative_tokens().unwrap().len(), shifted.len() * 5);
    }
}
