//! The relative encoding of semantic tokens of LSP 3.18, and the legend.

use precision_disassembly::{
    SemanticToken, TokenError, TokenLegend, TokenType, decode_relative, encode_relative,
};
use proptest::prelude::*;

fn token(line: u32, start: u32, length: u32, token_type: u32, modifiers: u32) -> SemanticToken {
    SemanticToken {
        line,
        start,
        length,
        token_type,
        modifiers,
    }
}

/// The example of the LSP 3.18 specification, "Semantic Tokens Request", "Integer Encoding for Tokens".
fn specification_tokens() -> [SemanticToken; 3] {
    [
        token(2, 5, 3, 0, 3),
        token(2, 10, 4, 1, 0),
        token(5, 2, 7, 2, 0),
    ]
}

const SPECIFICATION_DATA: [u32; 15] = [2, 5, 3, 0, 3, 0, 5, 4, 1, 0, 3, 2, 7, 2, 0];

#[test]
fn the_tokens_of_the_specification_example_encode_to_its_integers() {
    assert_eq!(
        encode_relative(&specification_tokens()).unwrap(),
        SPECIFICATION_DATA
    );
}

#[test]
fn the_integers_of_the_specification_example_decode_to_its_tokens() {
    assert_eq!(
        decode_relative(&SPECIFICATION_DATA).unwrap(),
        specification_tokens()
    );
}

#[test]
fn no_token_encodes_to_no_integer() {
    assert_eq!(encode_relative(&[]).unwrap(), Vec::<u32>::new());
    assert_eq!(decode_relative(&[]).unwrap(), Vec::new());
}

#[test]
fn the_start_is_relative_on_the_same_line_and_absolute_on_a_new_line() {
    let data = encode_relative(&[
        token(0, 4, 2, 0, 0),
        token(0, 9, 1, 0, 0),
        token(1, 3, 1, 0, 0),
    ])
    .unwrap();

    assert_eq!(data, [0, 4, 2, 0, 0, 0, 5, 1, 0, 0, 1, 3, 1, 0, 0]);
}

#[test]
fn a_token_on_an_earlier_line_than_its_predecessor_is_out_of_order() {
    assert_eq!(
        encode_relative(&[token(3, 0, 1, 0, 0), token(2, 0, 1, 0, 0)]),
        Err(TokenError::OutOfOrder { index: 1 })
    );
}

#[test]
fn a_token_that_starts_before_its_predecessor_on_the_same_line_is_out_of_order() {
    assert_eq!(
        encode_relative(&[token(3, 8, 1, 0, 0), token(3, 2, 1, 0, 0)]),
        Err(TokenError::OutOfOrder { index: 1 })
    );
}

#[test]
fn a_token_that_starts_inside_its_predecessor_overlaps_it() {
    assert_eq!(
        encode_relative(&[token(0, 0, 5, 0, 0), token(0, 4, 1, 0, 0)]),
        Err(TokenError::Overlapping { index: 1 })
    );
}

#[test]
fn a_token_that_starts_where_its_predecessor_starts_overlaps_it() {
    assert_eq!(
        encode_relative(&[token(0, 4, 0, 0, 0), token(0, 4, 1, 0, 0)]),
        Err(TokenError::Overlapping { index: 1 })
    );
}

#[test]
fn a_token_that_starts_where_its_predecessor_ends_is_accepted() {
    assert!(encode_relative(&[token(0, 0, 5, 0, 0), token(0, 5, 1, 0, 0)]).is_ok());
}

#[test]
fn data_that_are_not_a_whole_number_of_tokens_are_refused() {
    assert_eq!(
        decode_relative(&[0, 1, 2, 3]),
        Err(TokenError::IncompleteToken { length: 4 })
    );
    assert_eq!(
        decode_relative(&[0, 1, 2, 3, 4, 5]),
        Err(TokenError::IncompleteToken { length: 6 })
    );
}

#[test]
fn a_position_beyond_32_bits_is_refused() {
    assert_eq!(
        decode_relative(&[u32::MAX, 0, 1, 0, 0, 1, 0, 1, 0, 0]),
        Err(TokenError::PositionOverflow { index: 1 })
    );
    assert_eq!(
        decode_relative(&[0, u32::MAX, 1, 0, 0, 0, 1, 1, 0, 0]),
        Err(TokenError::PositionOverflow { index: 1 })
    );
}

#[test]
fn the_legend_lists_the_token_types_in_the_order_of_their_indexes() {
    let names = TokenLegend::token_types();

    assert_eq!(
        names,
        [
            "address",
            "mnemonic",
            "register",
            "immediate",
            "memory",
            "branchTarget",
            "invalid"
        ]
    );
    for kind in TokenType::ALL {
        assert_eq!(names[usize::try_from(kind.index()).unwrap()], kind.name());
    }
}

#[test]
fn the_legend_defines_no_token_modifier() {
    assert_eq!(TokenLegend::token_modifiers().len(), 0);
}

fn tokens_strategy() -> impl Strategy<Value = Vec<SemanticToken>> {
    // Each token is a gap from the end of the previous one on its line, or a new line with its own column.
    prop::collection::vec((0_u32..3, 0_u32..40, 1_u32..20, 0_u32..8, 0_u32..16), 0..40).prop_map(
        |steps| {
            let mut tokens = Vec::new();
            let mut line = 0_u32;
            let mut end = 0_u32;
            for (new_lines, gap, length, token_type, modifiers) in steps {
                let (next_line, start) = if new_lines == 0 && !tokens.is_empty() {
                    (line, end + gap)
                } else {
                    (line + new_lines.max(1), gap)
                };
                tokens.push(token(next_line, start, length, token_type, modifiers));
                line = next_line;
                end = start + length;
            }
            tokens
        },
    )
}

proptest! {
    #[test]
    fn decoding_the_encoding_gives_back_the_tokens(tokens in tokens_strategy()) {
        let data = encode_relative(&tokens).unwrap();

        prop_assert_eq!(data.len(), tokens.len() * 5);
        prop_assert_eq!(decode_relative(&data).unwrap(), tokens);
    }
}
