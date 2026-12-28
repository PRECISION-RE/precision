//! Length of encodings whose size the Intel manual fixes, and the mnemonics the library spells.

use precision_binary_model::VirtualAddress;
use precision_decoder::Decoder;
use precision_decoder_yaxpeax_x86::YaxpeaxDecoder;

/// An encoding, its length in bytes and the mnemonic the library spells for it.
///
/// The library spells `je` as `jz`, `int3` as `int` and the string operations without their size letter.
const ENCODINGS: [(&[u8], u8, &str); 14] = [
    (&[0x90], 1, "nop"),
    (&[0x55], 1, "push"),
    (&[0x5D], 1, "pop"),
    (&[0xC3], 1, "ret"),
    (&[0xCC], 1, "int"),
    (&[0x8B, 0xEC], 2, "mov"),
    (&[0x33, 0xC0], 2, "xor"),
    (&[0xEB, 0xFE], 2, "jmp"),
    (&[0x74, 0x05], 2, "jz"),
    (&[0xE8, 0x0A, 0x00, 0x00, 0x00], 5, "call"),
    (&[0x68, 0x78, 0x56, 0x34, 0x12], 5, "push"),
    (&[0x0F, 0x1F, 0x44, 0x00, 0x00], 5, "nop"),
    (&[0xF3, 0xA4], 2, "movs"),
    (&[0x0F, 0x0B], 2, "ud2"),
];

fn at_text_start() -> VirtualAddress {
    VirtualAddress::new(0x0040_1000)
}

#[test]
fn each_encoding_has_the_length_the_manual_gives_and_the_mnemonic_the_library_spells() {
    for (bytes, length, mnemonic) in ENCODINGS {
        let decoded = YaxpeaxDecoder
            .decode(bytes, at_text_start())
            .unwrap_or_else(|error| panic!("{bytes:02x?} did not decode: {error}"));

        assert_eq!(decoded.length().get(), length, "{bytes:02x?}");
        let typed = YaxpeaxDecoder.decode_typed(bytes, at_text_start()).unwrap();
        assert_eq!(typed, *decoded.typed());
        assert_eq!(typed.control_flow(), None);

        assert_eq!(decoded.mnemonic().as_str(), mnemonic, "{bytes:02x?}");
    }
}

#[test]
fn the_instruction_ends_where_its_length_says_whatever_follows_it() {
    let bytes = [0x8B, 0xEC, 0x90, 0x90, 0x90];

    let decoded = YaxpeaxDecoder.decode(&bytes, at_text_start()).unwrap();

    assert_eq!(decoded.length().get(), 2);
}

#[test]
fn the_decoder_names_itself() {
    assert_eq!(YaxpeaxDecoder.name(), "yaxpeax-x86");
}
