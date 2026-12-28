//! The comparison of two decoders along the sweep of the first.

use precision_decoder::DecodeError;
use precision_decoder_iced_x86::IcedDecoder;
use precision_decoder_yaxpeax_x86::YaxpeaxDecoder;
use precision_disassembly::{
    ComparedPosition, DecoderComparison, DecoderVerdict, ExplanationClass,
};

use crate::support::{BASE, ScriptedDecoder, base};

fn compare(
    primary: &ScriptedDecoder,
    secondary: &ScriptedDecoder,
    bytes: &[u8],
) -> Vec<ComparedPosition> {
    DecoderComparison::builder()
        .primary(primary)
        .secondary(secondary)
        .bytes(bytes)
        .start(base())
        .build()
        .unwrap()
        .collect()
}

fn disagreements(positions: &[ComparedPosition]) -> Vec<&precision_disassembly::Disagreement> {
    positions
        .iter()
        .filter_map(ComparedPosition::disagreement)
        .collect()
}

fn decoded(length: u8, mnemonic: &str) -> DecoderVerdict {
    DecoderVerdict::Decoded {
        length: precision_decoder::InstructionLength::new(length).unwrap(),
        mnemonic: precision_decoder::Mnemonic::new(mnemonic).unwrap(),
    }
}

#[test]
fn two_decoders_that_read_alike_do_not_disagree() {
    let first = ScriptedDecoder::named("first").instruction(0x90, 1, "nop");
    let second = ScriptedDecoder::named("second").instruction(0x90, 1, "nop");

    let positions = compare(&first, &second, &[0x90, 0x90, 0x90]);

    assert_eq!(positions.len(), 3);
    assert_eq!(disagreements(&positions).len(), 0);
}

#[test]
fn a_difference_of_mnemonic_is_listed_with_its_address_bytes_and_both_verdicts() {
    let first = ScriptedDecoder::named("first")
        .instruction(0x90, 1, "nop")
        .instruction(0x40, 2, "inc");
    let second = ScriptedDecoder::named("second")
        .instruction(0x90, 1, "nop")
        .instruction(0x40, 2, "incr");

    let positions = compare(&first, &second, &[0x90, 0x40, 0x07]);
    let listed = disagreements(&positions);

    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].address().get(), BASE + 1);
    assert_eq!(listed[0].bytes(), [0x40, 0x07]);
    assert_eq!(listed[0].primary(), &decoded(2, "inc"));
    assert_eq!(listed[0].secondary(), &decoded(2, "incr"));
}

#[test]
fn a_difference_of_length_is_listed_with_the_bytes_of_the_longer_instruction() {
    let first = ScriptedDecoder::named("first").instruction(0x40, 2, "inc");
    let second = ScriptedDecoder::named("second").instruction(0x40, 4, "inc");

    let positions = compare(&first, &second, &[0x40, 1, 2, 3]);
    let listed = disagreements(&positions);

    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].bytes(), [0x40, 1, 2, 3]);
    assert_eq!(listed[0].primary(), &decoded(2, "inc"));
    assert_eq!(listed[0].secondary(), &decoded(4, "inc"));
}

#[test]
fn the_second_decoder_restarts_at_each_instruction_of_the_first_so_one_difference_does_not_cascade()
{
    // The first decoder does not know 0x41 and reads the five 0x40 after it as two instructions of two bytes and a
    // lone byte. The second reads 0x41 as an instruction of four bytes, which covers the first two instructions of
    // the first decoder. Were the second carried along by its own lengths it would sit inside the second
    // instruction of the first and every later position would differ; restarted, it agrees there.
    let first = ScriptedDecoder::named("first").instruction(0x40, 2, "inc");
    let second = ScriptedDecoder::named("second")
        .instruction(0x40, 2, "inc")
        .instruction(0x41, 4, "inc");

    let positions = compare(&first, &second, &[0x41, 0x40, 0x40, 0x40, 0x40, 0x40]);

    assert_eq!(positions.len(), 4);
    let listed = disagreements(&positions);
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].address().get(), BASE);
    assert_eq!(listed[0].bytes(), [0x41, 0x40, 0x40, 0x40]);
    assert_eq!(
        listed[0].primary(),
        &DecoderVerdict::Failed(DecodeError::Invalid)
    );
    assert_eq!(listed[0].secondary(), &decoded(4, "inc"));
}

#[test]
fn an_instruction_one_decoder_reads_and_the_other_does_not_is_a_difference() {
    let first = ScriptedDecoder::named("first").instruction(0x40, 2, "inc");
    let second = ScriptedDecoder::named("second");

    let positions = compare(&first, &second, &[0x40, 0x01]);
    let listed = disagreements(&positions);

    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].bytes(), [0x40, 0x01]);
    assert_eq!(listed[0].primary(), &decoded(2, "inc"));
    assert_eq!(
        listed[0].secondary(),
        &DecoderVerdict::Failed(DecodeError::Invalid)
    );
}

#[test]
fn a_byte_the_first_decoder_refuses_and_the_second_reads_is_a_difference_over_the_second_bytes() {
    let first = ScriptedDecoder::named("first");
    let second = ScriptedDecoder::named("second").instruction(0x40, 3, "inc");

    let positions = compare(&first, &second, &[0x40, 1, 2, 0x40, 1, 2]);
    let listed = disagreements(&positions);

    // The first decoder refuses byte after byte; the second reads at the first, fourth positions only.
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].bytes(), [0x40, 1, 2]);
    assert_eq!(listed[0].address().get(), BASE);
    assert_eq!(listed[1].address().get(), BASE + 3);
}

#[test]
fn two_decoders_that_both_read_no_instruction_agree_whatever_their_reasons() {
    let first = ScriptedDecoder::named("first").failing(0x40, DecodeError::Invalid);
    let second = ScriptedDecoder::named("second").failing(0x40, DecodeError::Truncated);

    let positions = compare(&first, &second, &[0x40]);

    assert_eq!(positions.len(), 1);
    assert_eq!(disagreements(&positions).len(), 0);
}

#[test]
fn the_bytes_of_a_difference_stop_at_the_end_of_the_input() {
    let first = ScriptedDecoder::named("first").instruction(0x40, 1, "inc");
    let second = ScriptedDecoder::named("second").instruction(0x40, 6, "inc");

    let positions = compare(&first, &second, &[0x40, 0x01]);
    let listed = disagreements(&positions);

    // The second decoder claims six bytes over two: it is cut short, so both read: the first an instruction and
    // the second nothing.
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].bytes(), [0x40]);
    assert_eq!(
        listed[0].secondary(),
        &DecoderVerdict::Failed(DecodeError::Truncated)
    );
}

#[test]
fn a_disagreement_a_rule_does_not_cover_has_no_explanation() {
    let first = ScriptedDecoder::named("first").instruction(0x40, 2, "inc");
    let second = ScriptedDecoder::named("second").instruction(0x40, 2, "incr");

    let positions = compare(&first, &second, &[0x40, 0x01]);

    assert_eq!(disagreements(&positions)[0].explanation(), None);
}

#[test]
fn the_real_decoders_disagree_on_the_spelling_of_a_jump_and_the_difference_is_explained() {
    let positions: Vec<ComparedPosition> = DecoderComparison::builder()
        .primary(&IcedDecoder)
        .secondary(&YaxpeaxDecoder)
        .bytes(&[0x75, 0x05, 0x90])
        .start(base())
        .build()
        .unwrap()
        .collect();

    let listed = disagreements(&positions);

    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].bytes(), [0x75, 0x05]);
    assert_eq!(listed[0].primary(), &decoded(2, "jne"));
    assert_eq!(listed[0].secondary(), &decoded(2, "jnz"));
    assert_eq!(
        listed[0].explanation(),
        Some(ExplanationClass::ConditionCodeSynonym)
    );
}
