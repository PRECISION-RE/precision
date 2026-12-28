//! Typed instruction operand evidence independent of formatted assembly.

use precision_binary_model::VirtualAddress;
use precision_decoder::{ControlFlow, Decoder, MemoryImmediateStore, X86Register32};
use precision_decoder_iced_x86::IcedDecoder;

#[test]
fn immediate_pushes_preserve_the_complete_32_bit_stack_value() {
    for (bytes, expected) in [
        (&[0x68, 0, 0x30, 0x40, 0][..], 0x0040_3000),
        (&[0x68, 0xff, 0xff, 0xff, 0xff][..], u32::MAX),
        (&[0x6a, 0xff][..], u32::MAX),
        (&[0x6a, 0][..], 0),
    ] {
        let typed = IcedDecoder
            .decode_typed(bytes, VirtualAddress::new(0))
            .unwrap();
        assert_eq!(typed.pushed_immediate(), Some(expected));
        assert_eq!(typed.control_flow(), Some(ControlFlow::Next));
        assert_eq!(
            IcedDecoder
                .decode(bytes, VirtualAddress::new(0))
                .unwrap()
                .typed(),
            &typed
        );
    }
    for bytes in [
        &[0x66, 0x68, 0, 0][..],
        &[0x66, 0x6a, 0][..],
        &[0x50][..],
        &[0xff, 0x35, 0, 0x30, 0x40, 0][..],
        &[0xb8, 0, 0x30, 0x40, 0][..],
    ] {
        assert_eq!(
            IcedDecoder
                .decode_typed(bytes, VirtualAddress::new(0))
                .unwrap()
                .pushed_immediate(),
            None
        );
    }
    assert!(
        IcedDecoder
            .decode_typed(&[0x68, 0, 0], VirtualAddress::new(0))
            .is_err()
    );
}

#[test]
fn immediate_register_assignments_require_a_full_width_mov() {
    for (bytes, register) in [
        (&[0xb8, 0xff, 0xff, 0xff, 0xff][..], X86Register32::Eax),
        (&[0xbf, 0, 0, 0, 0][..], X86Register32::Edi),
        (&[0xc7, 0xc1, 0, 0, 0, 0][..], X86Register32::Ecx),
    ] {
        let instruction = IcedDecoder
            .decode_typed(bytes, VirtualAddress::new(0))
            .unwrap();
        let assignment = instruction.register_immediate().unwrap();
        assert_eq!(assignment.register, register);
        assert_eq!(
            assignment.value,
            if register == X86Register32::Eax {
                u32::MAX
            } else {
                0
            }
        );
        assert_eq!(
            IcedDecoder
                .decode(bytes, VirtualAddress::new(0))
                .unwrap()
                .typed(),
            &instruction
        );
    }
    for bytes in [
        &[0x66, 0xb8, 0, 0][..],
        &[0xb0, 0][..],
        &[0x05, 0, 0, 0, 0][..],
        &[0x89, 0xc1][..],
    ] {
        assert!(
            IcedDecoder
                .decode_typed(bytes, VirtualAddress::new(0))
                .unwrap()
                .register_immediate()
                .is_none()
        );
    }
}

#[test]
fn immediate_memory_writes_preserve_base_displacement_and_full_unsigned_value() {
    for (bytes, base, displacement) in [
        (
            &[0xc7, 0x01, 0xff, 0xff, 0xff, 0xff][..],
            X86Register32::Ecx,
            0,
        ),
        (
            &[0xc7, 0x46, 8, 0xff, 0xff, 0xff, 0xff][..],
            X86Register32::Esi,
            8,
        ),
        (
            &[0xc7, 0x45, 0xfc, 0xff, 0xff, 0xff, 0xff][..],
            X86Register32::Ebp,
            -4,
        ),
        (
            &[0xc7, 0x44, 0x24, 12, 0xff, 0xff, 0xff, 0xff][..],
            X86Register32::Esp,
            12,
        ),
    ] {
        let typed = IcedDecoder
            .decode_typed(bytes, VirtualAddress::new(0x0040_1000))
            .unwrap();
        assert_eq!(typed.length().get() as usize, bytes.len());
        assert_eq!(typed.control_flow(), Some(ControlFlow::Next));
        assert_eq!(
            typed.memory_immediate_store(),
            Some(
                MemoryImmediateStore::builder()
                    .base(base)
                    .displacement(displacement)
                    .value(u32::MAX)
                    .build()
            )
        );
    }
}

#[test]
fn subword_indexed_absolute_segmented_and_register_writes_are_not_base_immediate_stores() {
    for bytes in [
        &[0x66, 0xc7, 0x01, 0x34, 0x12][..],
        &[0xc6, 0x01, 0x12][..],
        &[0xc7, 0x04, 0x88, 0, 0x20, 0x40, 0][..],
        &[0xc7, 0x05, 0, 0x20, 0x40, 0, 0, 0x10, 0x40, 0][..],
        &[0x64, 0xc7, 0x01, 0, 0x20, 0x40, 0][..],
        &[0x67, 0xc7, 0x07, 0, 0x20, 0x40, 0][..],
        &[0xb9, 0, 0x20, 0x40, 0][..],
    ] {
        assert_eq!(
            IcedDecoder
                .decode_typed(bytes, VirtualAddress::new(0))
                .unwrap()
                .memory_immediate_store(),
            None,
            "{bytes:02x?}"
        );
    }
}
