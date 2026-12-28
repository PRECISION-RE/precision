use precision_binary_model::VirtualAddress;
use precision_decoder::{Decoder, ProloguePattern};
use precision_decoder_iced_x86::IcedDecoder;

#[test]
fn complete_frame_setup_patterns_use_actual_operand_width_and_registers() {
    for (bytes, pattern, length) in [
        (&[0x55, 0x8b, 0xec][..], ProloguePattern::FramePointer, 3),
        (&[0x55, 0x89, 0xe5][..], ProloguePattern::FramePointer, 3),
        (
            &[0x8b, 0xff, 0x55, 0x8b, 0xec][..],
            ProloguePattern::HotpatchFramePointer,
            5,
        ),
        (
            &[0x89, 0xff, 0x55, 0x89, 0xe5][..],
            ProloguePattern::HotpatchFramePointer,
            5,
        ),
        (&[0xc8, 0x20, 0, 0][..], ProloguePattern::EnterFrame, 4),
    ] {
        let evidence = IcedDecoder
            .probe_function_prologue(bytes, VirtualAddress::new(0))
            .unwrap();
        assert_eq!(evidence.pattern, pattern);
        assert_eq!(evidence.length.get(), length);
        let end = VirtualAddress::new(u64::MAX - u64::from(length));
        assert_eq!(
            IcedDecoder.probe_function_prologue(bytes, end),
            Some(evidence)
        );
        assert_eq!(
            IcedDecoder.probe_function_prologue(bytes, VirtualAddress::new(u64::MAX)),
            None
        );
    }
}

#[test]
fn incomplete_other_widths_and_unrelated_register_moves_are_not_prologues() {
    for bytes in [
        &[][..],
        &[0x55][..],
        &[0x55, 0x8b][..],
        &[0x53, 0x8b, 0xec][..],
        &[0x55, 0x8b, 0xe5][..],
        &[0x55, 0x66, 0x8b, 0xec][..],
        &[0x66, 0x55, 0x8b, 0xec][..],
        &[0x8b, 0xff, 0x55][..],
        &[0xc8, 0x20, 0][..],
        &[0xc8, 0x20, 0, 1][..],
        &[0x66, 0xc8, 0x20, 0, 0][..],
        &[0xb8, 0x55, 0x8b, 0xec, 0][..],
    ] {
        assert_eq!(
            IcedDecoder.probe_function_prologue(bytes, VirtualAddress::new(0)),
            None
        );
    }
}
