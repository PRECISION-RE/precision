//! Bytes that are no instruction, and the guarantee that no byte makes the decoder panic.

use precision_binary_model::VirtualAddress;
use precision_decoder::{DecodeError, Decoder};
use precision_decoder_iced_x86::IcedDecoder;
use proptest::prelude::*;

fn at_text_start() -> VirtualAddress {
    VirtualAddress::new(0x0040_1000)
}

#[test]
fn no_byte_gives_the_error_that_says_so() {
    assert_eq!(
        IcedDecoder.decode(&[], at_text_start()),
        Err(DecodeError::NoBytes)
    );
}

#[test]
fn an_instruction_cut_short_gives_the_truncated_error() {
    for bytes in [&[0xE8_u8, 0x0A][..], &[0x0F], &[0x8B]] {
        assert_eq!(
            IcedDecoder.decode(bytes, at_text_start()),
            Err(DecodeError::Truncated),
            "{bytes:02x?}"
        );
    }
}

#[test]
fn bytes_that_encode_nothing_give_the_invalid_error() {
    // The opcode 0F 04 is unassigned in 32-bit mode.
    assert_eq!(
        IcedDecoder.decode(&[0x0F, 0x04, 0x00, 0x00], at_text_start()),
        Err(DecodeError::Invalid)
    );
}

proptest! {
    #[test]
    fn no_sequence_of_bytes_panics_and_an_instruction_never_outruns_its_bytes(
        bytes in prop::collection::vec(any::<u8>(), 0..24),
        address in any::<u64>(),
    ) {
        let full = IcedDecoder.decode(&bytes, VirtualAddress::new(address));
        prop_assert_eq!(
            IcedDecoder.decode_typed(&bytes, VirtualAddress::new(address)),
            full.as_ref().map(|decoded| *decoded.typed()).map_err(Clone::clone)
        );
        if let Ok(decoded) = full {
            prop_assert!(usize::from(decoded.length().get()) <= bytes.len());
        }
    }
}
