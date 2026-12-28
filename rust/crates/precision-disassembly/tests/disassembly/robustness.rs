//! Whatever the bytes, the sweep and the comparison neither panic nor leave a byte uncovered.

use crate::support::document;
use precision_binary_model::VirtualAddress;
use precision_decoder::Decoder;
use precision_decoder_iced_x86::IcedDecoder;
use precision_decoder_yaxpeax_x86::YaxpeaxDecoder;
use precision_disassembly::{DecoderComparison, LinearSweep, SweepEntry, decode_relative};
use proptest::prelude::*;

fn bytes_strategy() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..256)
}

fn assert_contiguous_cover(decoder: &dyn Decoder, bytes: &[u8], start: u64) {
    let entries: Vec<SweepEntry> = LinearSweep::builder()
        .decoder(decoder)
        .bytes(bytes)
        .start(VirtualAddress::new(start))
        .build()
        .unwrap()
        .collect();

    let mut expected = start;
    for entry in &entries {
        assert_eq!(entry.address().get(), expected);
        expected += u64::from(entry.length());
    }
    assert_eq!(expected - start, u64::try_from(bytes.len()).unwrap());
}

proptest! {
    #[test]
    fn the_sweep_with_iced_covers_every_byte_once_in_order(
        bytes in bytes_strategy(),
        start in 0_u64..0x1_0000_0000,
    ) {
        assert_contiguous_cover(&IcedDecoder, &bytes, start);
    }

    #[test]
    fn the_sweep_with_yaxpeax_covers_every_byte_once_in_order(
        bytes in bytes_strategy(),
        start in 0_u64..0x1_0000_0000,
    ) {
        assert_contiguous_cover(&YaxpeaxDecoder, &bytes, start);
    }

    #[test]
    fn the_comparison_visits_each_entry_of_the_first_decoder_and_lists_only_real_differences(
        bytes in bytes_strategy(),
    ) {
        let start = VirtualAddress::new(0x0040_1000);
        let positions: Vec<_> = DecoderComparison::builder().primary(&IcedDecoder).secondary(&YaxpeaxDecoder).bytes(&bytes).start(start).build()
            .unwrap()
            .collect();
        let sweep = LinearSweep::builder().decoder(&IcedDecoder).bytes(&bytes).start(start).build().unwrap();

        prop_assert_eq!(positions.len(), sweep.count());
        for position in &positions {
            if let Some(disagreement) = position.disagreement() {
                prop_assert_eq!(disagreement.address(), position.address());
                prop_assert!(!disagreement.bytes().is_empty());
                prop_assert!(!disagreement.primary().agrees_with(disagreement.secondary()));
            }
        }
    }

    #[test]
    fn the_document_of_any_sweep_has_one_line_per_entry_and_tokens_that_encode(
        bytes in bytes_strategy(),
    ) {
        let entries: Vec<SweepEntry> =
            LinearSweep::builder().decoder(&IcedDecoder).bytes(&bytes).start(VirtualAddress::new(0x0040_1000)).build()
                .unwrap()
                .collect();

        let document = document(&entries);

        prop_assert_eq!(document.lines().len(), entries.len());
        prop_assert_eq!(decode_relative(document.relative_tokens()).unwrap(), document.tokens());
        prop_assert_eq!(document.text().lines().count(), entries.len());
    }
}
