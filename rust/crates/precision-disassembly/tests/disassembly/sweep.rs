//! The linear sweep: every byte is covered once, a byte that starts no instruction is listed and skipped.

use precision_binary_model::VirtualAddress;
use precision_decoder::DecodeError;
use precision_decoder_iced_x86::IcedDecoder;
use precision_disassembly::{LinearSweep, SweepEntry, SweepError};

use crate::support::{BASE, ScriptedDecoder, base};

fn scripted() -> ScriptedDecoder {
    ScriptedDecoder::named("scripted")
        .instruction(0x90, 1, "nop")
        .instruction(0xE8, 5, "call")
        .instruction(0x10, 4, "wide")
        .failing(0xCE, DecodeError::Truncated)
}

fn swept(bytes: &[u8]) -> Vec<SweepEntry> {
    let decoder = scripted();
    LinearSweep::builder()
        .decoder(&decoder)
        .bytes(bytes)
        .start(base())
        .build()
        .unwrap()
        .collect()
}

#[test]
fn the_entries_follow_the_lengths_of_the_instructions_from_the_start_address() {
    let entries = swept(&[0x90, 0xE8, 1, 2, 3, 4, 0x90]);

    let positions: Vec<(u64, u8)> = entries
        .iter()
        .map(|entry| (entry.address().get(), entry.length()))
        .collect();
    assert_eq!(positions, [(BASE, 1), (BASE + 1, 5), (BASE + 6, 1)]);
}

#[test]
fn an_instruction_entry_holds_what_the_decoder_read() {
    let entries = swept(&[0xE8, 1, 2, 3, 4]);

    let SweepEntry::Instruction {
        address,
        instruction,
    } = &entries[0]
    else {
        panic!("expected an instruction, got {:?}", entries[0]);
    };
    assert_eq!(*address, base());
    assert_eq!(instruction.mnemonic().as_str(), "call");
    assert_eq!(instruction.length().get(), 5);
}

#[test]
fn a_byte_that_starts_no_instruction_is_listed_with_its_error_and_the_sweep_goes_on_one_byte_further()
 {
    let entries = swept(&[0xFF, 0xCE, 0x90]);

    assert_eq!(
        entries
            .iter()
            .map(|entry| (entry.address().get(), entry.length()))
            .collect::<Vec<_>>(),
        [(BASE, 1), (BASE + 1, 1), (BASE + 2, 1)]
    );
    assert!(matches!(
        entries[0],
        SweepEntry::Invalid {
            byte: 0xFF,
            error: DecodeError::Invalid,
            ..
        }
    ));
    assert!(matches!(
        entries[1],
        SweepEntry::Invalid {
            byte: 0xCE,
            error: DecodeError::Truncated,
            ..
        }
    ));
    assert!(matches!(entries[2], SweepEntry::Instruction { .. }));
}

#[test]
fn an_instruction_that_claims_more_bytes_than_remain_is_an_invalid_byte() {
    // The scripted decoder says 0x10 starts a four-byte instruction, and only two bytes remain.
    let entries = swept(&[0x90, 0x10, 0x90]);

    assert_eq!(entries.len(), 3);
    assert!(matches!(
        entries[1],
        SweepEntry::Invalid {
            byte: 0x10,
            error: DecodeError::Truncated,
            ..
        }
    ));
    assert!(matches!(entries[2], SweepEntry::Instruction { .. }));
}

#[test]
fn no_byte_gives_no_entry() {
    assert_eq!(swept(&[]).len(), 0);
}

#[test]
fn bytes_that_run_past_the_address_space_are_refused_before_the_sweep_starts() {
    let decoder = scripted();

    let refused = LinearSweep::builder()
        .decoder(&decoder)
        .bytes(&[0x90; 4])
        .start(VirtualAddress::new(u64::MAX - 2))
        .build();

    assert_eq!(
        refused.unwrap_err(),
        SweepError::RangeOverflowsAddressSpace {
            start: u64::MAX - 2,
            length: 4,
        }
    );
}

#[test]
fn bytes_that_end_exactly_at_the_end_of_the_address_space_are_swept() {
    let decoder = scripted();

    let entries: Vec<SweepEntry> = LinearSweep::builder()
        .decoder(&decoder)
        .bytes(&[0x90; 3])
        .start(VirtualAddress::new(u64::MAX - 3))
        .build()
        .unwrap()
        .collect();

    assert_eq!(entries.len(), 3);
    assert_eq!(entries[2].address().get(), u64::MAX - 1);
}

#[test]
fn the_real_decoder_reads_a_function_prologue_and_epilogue() {
    // push ebp; mov ebp, esp; sub esp, 0x10; xor eax, eax; leave; ret
    let bytes = [0x55, 0x8B, 0xEC, 0x83, 0xEC, 0x10, 0x33, 0xC0, 0xC9, 0xC3];

    let mnemonics: Vec<String> = LinearSweep::builder()
        .decoder(&IcedDecoder)
        .bytes(&bytes)
        .start(base())
        .build()
        .unwrap()
        .map(|entry| match entry {
            SweepEntry::Instruction { instruction, .. } => instruction.mnemonic().to_string(),
            SweepEntry::Invalid { .. } => "invalid".to_owned(),
        })
        .collect();

    assert_eq!(mnemonics, ["push", "mov", "sub", "xor", "leave", "ret"]);
}
