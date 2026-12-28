use super::EntryPattern;
use crate::SeedOrigin;
use precision_binary_model::VirtualAddress;
use precision_decoder_iced_x86::IcedDecoder;
use std::collections::BTreeSet;

#[test]
fn only_complete_near_full_width_declared_import_jumps_supply_thunk_evidence() {
    let slots = BTreeSet::from([VirtualAddress::new(0x0040_1150)]);
    let address = VirtualAddress::new(0x0040_1000);
    let pattern = EntryPattern::probe(
        &IcedDecoder,
        &[0xff, 0x25, 0x50, 0x11, 0x40, 0],
        address,
        &slots,
    )
    .unwrap();
    assert_eq!(pattern.length.get(), 6);
    assert_eq!(pattern.evidence.origin, SeedOrigin::ImportThunk);
    assert_eq!(
        pattern.evidence.source,
        Some(VirtualAddress::new(0x0040_1150))
    );
    for bytes in [
        &[0x66, 0xff, 0x25, 0x50, 0x11, 0x40, 0][..],
        &[0x64, 0xff, 0x25, 0x50, 0x11, 0x40, 0],
        &[0xff, 0x2d, 0x50, 0x11, 0x40, 0],
        &[0xff, 0x15, 0x50, 0x11, 0x40, 0],
        &[0xff, 0x25, 0x51, 0x11, 0x40, 0],
        &[0xff, 0x25, 0x50, 0x11, 0x40],
        &[0xff, 0xe0],
    ] {
        assert!(EntryPattern::probe(&IcedDecoder, bytes, address, &slots).is_none());
    }
}

#[test]
fn declared_import_lookup_preserves_complete_frame_evidence_and_its_original_source() {
    let slots = BTreeSet::from([VirtualAddress::new(0x0040_1150)]);
    let address = VirtualAddress::new(0x0040_1000);
    let pattern = EntryPattern::probe(&IcedDecoder, &[0x55, 0x8b, 0xec], address, &slots).unwrap();
    assert_eq!(pattern.length.get(), 3);
    assert_eq!(pattern.evidence.origin, SeedOrigin::ProloguePattern);
    assert_eq!(pattern.evidence.source, Some(address));
}
