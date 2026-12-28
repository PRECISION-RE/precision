//! Original instruction encoding field positions.

use precision_binary_model::VirtualAddress;
use precision_decoder::Decoder;
use precision_decoder_iced_x86::IcedDecoder;

#[test]
fn original_constant_fields_preserve_call_displacement_immediates_and_implicit_absence() {
    for (bytes, displacement, immediate, second) in [
        (&[0xe8, 0, 0, 0, 0][..], None, Some((1, 4)), None),
        (&[0xff, 0x24, 0x85, 0, 0, 0, 0], Some((3, 4)), None, None),
        (
            &[0xc7, 0x05, 0, 0, 0, 0, 1, 2, 3, 4],
            Some((2, 4)),
            Some((6, 4)),
            None,
        ),
        (&[0xc8, 0x20, 0, 0], None, Some((1, 2)), Some((3, 1))),
        (&[0xd1, 0xe0], None, None, None),
        (&[0xc3], None, None, None),
    ] {
        let typed = IcedDecoder
            .decode_typed(bytes, VirtualAddress::new(0x1000))
            .unwrap();
        let plain = IcedDecoder
            .decode(bytes, VirtualAddress::new(0x1000))
            .unwrap();
        assert_eq!(*plain.typed(), typed);
        let fields = typed.byte_fields().unwrap();
        let positions = |field: Option<precision_decoder::InstructionByteSpan>| {
            field.map(|span| (span.offset().get(), span.length().get()))
        };
        assert_eq!(positions(fields.displacement()), displacement);
        assert_eq!(positions(fields.immediate()), immediate);
        assert_eq!(positions(fields.second_immediate()), second);
        assert_eq!(fields.length(), typed.length());
    }
}
