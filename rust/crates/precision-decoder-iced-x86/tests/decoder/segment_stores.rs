use precision_binary_model::VirtualAddress;
use precision_decoder::{
    AbsoluteRegisterStore, ControlFlow, Decoder, RegisterAddress, X86Register32, X86SegmentRegister,
};
use precision_decoder_iced_x86::IcedDecoder;

#[test]
fn absolute_register_stores_preserve_segments_offsets_and_full_width_values() {
    for (prefix, segment) in [
        (0x26, X86SegmentRegister::Es),
        (0x2e, X86SegmentRegister::Cs),
        (0x36, X86SegmentRegister::Ss),
        (0x3e, X86SegmentRegister::Ds),
        (0x64, X86SegmentRegister::Fs),
        (0x65, X86SegmentRegister::Gs),
    ] {
        let bytes = [prefix, 0xa3, 0xff, 0xff, 0xff, 0xff];
        let typed = IcedDecoder
            .decode_typed(&bytes, VirtualAddress::new(0))
            .unwrap();
        assert_eq!(
            typed.absolute_register_store(),
            Some(
                AbsoluteRegisterStore::builder()
                    .segment(segment)
                    .offset(u32::MAX)
                    .value_register(X86Register32::Eax)
                    .build()
            )
        );
        assert_eq!(typed.control_flow(), Some(ControlFlow::Next));
        assert_eq!(
            IcedDecoder
                .decode(&bytes, VirtualAddress::new(0))
                .unwrap()
                .typed(),
            &typed
        );
    }
    for bytes in [
        &[0x64, 0xa3, 0, 0, 0, 0][..],
        &[0x64, 0x89, 0x05, 0, 0, 0, 0][..],
        &[0x67, 0x64, 0xa3, 0, 0][..],
    ] {
        assert_eq!(
            IcedDecoder
                .decode_typed(bytes, VirtualAddress::new(0))
                .unwrap()
                .absolute_register_store(),
            Some(
                AbsoluteRegisterStore::builder()
                    .segment(X86SegmentRegister::Fs)
                    .offset(0)
                    .value_register(X86Register32::Eax)
                    .build()
            )
        );
    }
    let ordinary = IcedDecoder
        .decode_typed(&[0x89, 0x3d, 0, 0, 0, 0], VirtualAddress::new(0))
        .unwrap();
    assert_eq!(
        ordinary.absolute_register_store().unwrap().segment,
        X86SegmentRegister::Ds
    );
    assert_eq!(
        ordinary.absolute_register_store().unwrap().value_register,
        X86Register32::Edi
    );
}

#[test]
fn unsupported_width_register_index_base_and_read_forms_are_not_absolute_stores() {
    for bytes in [
        &[0x66, 0x64, 0xa3, 0, 0, 0, 0][..],
        &[0x64, 0xa2, 0, 0, 0, 0][..],
        &[0x64, 0x89, 0x00][..],
        &[0x64, 0x89, 0x04, 0x88][..],
        &[0x64, 0xc7, 0x05, 0, 0, 0, 0, 0, 0, 0, 0][..],
        &[0x64, 0xa1, 0, 0, 0, 0][..],
        &[0x89, 0xc1][..],
    ] {
        assert_eq!(
            IcedDecoder
                .decode_typed(bytes, VirtualAddress::new(0))
                .unwrap()
                .absolute_register_store(),
            None,
            "{bytes:02x?}"
        );
    }
    assert!(
        IcedDecoder
            .decode_typed(&[0x64, 0xa3, 0, 0], VirtualAddress::new(0))
            .is_err()
    );
}

#[test]
fn effective_address_assignments_preserve_register_base_and_signed_displacement() {
    for (bytes, destination, base, displacement) in [
        (
            &[0x8d, 0x45, 0xf0][..],
            X86Register32::Eax,
            X86Register32::Ebp,
            -16,
        ),
        (
            &[0x64, 0x8d, 0x45, 0xf0][..],
            X86Register32::Eax,
            X86Register32::Ebp,
            -16,
        ),
        (
            &[0x8d, 0x7d, 0x48][..],
            X86Register32::Edi,
            X86Register32::Ebp,
            72,
        ),
        (
            &[0x8d, 0x84, 0x24, 0x10, 0, 0, 0][..],
            X86Register32::Eax,
            X86Register32::Esp,
            16,
        ),
    ] {
        let typed = IcedDecoder
            .decode_typed(bytes, VirtualAddress::new(0))
            .unwrap();
        assert_eq!(
            typed.register_address(),
            Some(
                RegisterAddress::builder()
                    .destination(destination)
                    .base(base)
                    .displacement(displacement)
                    .build()
            )
        );
        assert_eq!(
            IcedDecoder
                .decode(bytes, VirtualAddress::new(0))
                .unwrap()
                .typed(),
            &typed
        );
    }
    for bytes in [
        &[0x66, 0x8d, 0x45, 0xf0][..],
        &[0x67, 0x8d, 0x07][..],
        &[0x8d, 0x04, 0x48][..],
        &[0x8d, 0x05, 0, 0, 0, 0][..],
        &[0x8b, 0x45, 0xf0][..],
    ] {
        assert_eq!(
            IcedDecoder
                .decode_typed(bytes, VirtualAddress::new(0))
                .unwrap()
                .register_address(),
            None,
            "{bytes:02x?}"
        );
    }
}
