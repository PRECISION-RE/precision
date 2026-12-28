//! Code sweeps and decoder disagreement counts over a generated image.

mod support;

use std::hint::black_box;

use criterion::Criterion;
use precision_binary_model::VirtualAddress;
use precision_decoder::Decoder;
use precision_decoder_iced_x86::IcedDecoder;
use precision_decoder_yaxpeax_x86::YaxpeaxDecoder;
use precision_disassembly::{DecoderComparison, LinearSweep, SectionCode};
use precision_fixtures::repeated_code_image;
use precision_loader::Loader;
use precision_loader_object::ObjectLoader;
use precision_resource_bounds::ResourceBounds;

use support::SetupError;
use support::constants::CODE_SECTION;

fn main() -> Result<(), SetupError> {
    let bytes = repeated_code_image();
    let image = ObjectLoader.load(&bytes, &ResourceBounds::default())?;
    let code = SectionCode::named(&image, &bytes, CODE_SECTION)?;
    let mut criterion = Criterion::default().configure_from_args();
    sweep_with(
        &mut criterion,
        "linear_disassembly_of_text_with_iced",
        &IcedDecoder,
        code.bytes(),
        code.start(),
    );
    sweep_with(
        &mut criterion,
        "linear_disassembly_of_text_with_yaxpeax",
        &YaxpeaxDecoder,
        code.bytes(),
        code.start(),
    );
    criterion.bench_function("comparison_of_the_decoders_over_text", |bencher| {
        bencher.iter(|| {
            let compared = DecoderComparison::builder()
                .primary(&IcedDecoder)
                .secondary(&YaxpeaxDecoder)
                .bytes(black_box(code.bytes()))
                .start(code.start())
                .build()
                .map(|comparison| {
                    comparison
                        .filter(|position| position.disagreement().is_some())
                        .count()
                });
            assert!(
                compared.is_ok(),
                "decoder comparison benchmark failed: {:?}",
                compared.as_ref().err()
            );
            black_box(compared)
        });
    });
    criterion.final_summary();
    Ok(())
}

fn sweep_with(
    criterion: &mut Criterion,
    name: &str,
    decoder: &dyn Decoder,
    bytes: &[u8],
    start: VirtualAddress,
) {
    criterion.bench_function(name, |bencher| {
        bencher.iter(|| {
            let swept = LinearSweep::builder()
                .decoder(decoder)
                .bytes(black_box(bytes))
                .start(start)
                .build()
                .map(Iterator::count);
            assert!(
                swept.is_ok(),
                "linear sweep benchmark failed: {:?}",
                swept.as_ref().err()
            );
            black_box(swept)
        });
    });
}
