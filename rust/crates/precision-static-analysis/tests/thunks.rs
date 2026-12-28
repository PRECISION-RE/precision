//! Entry-jump hypotheses and import resolution through synthetic PE32 images.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test fixtures and assertions"
)]

use precision_binary_model::VirtualAddress;
use precision_decoder::Decoder;
use precision_decoder_iced_x86::IcedDecoder;
use precision_fixtures::{SMALL_IMAGE_TEXT_ADDRESS, import_thunk_image, small_image};
use precision_loader::{ImportKind, Loader};
use precision_loader_object::ObjectLoader;
use precision_pass_host::{Pass, PassBudget, PassIdentity, PassStop};
use precision_resource_bounds::ResourceBounds;
use precision_static_analysis::{RecursiveAnalysis, StaticAnalysis, TransferDestination};

fn address(offset: u64) -> VirtualAddress {
    VirtualAddress::new(SMALL_IMAGE_TEXT_ADDRESS + offset)
}

fn analyze(bytes: &[u8], bounds: ResourceBounds) -> Result<StaticAnalysis, PassStop> {
    analyze_with(bytes, bounds, &IcedDecoder)
}

fn analyze_with(
    bytes: &[u8],
    bounds: ResourceBounds,
    decoder: &dyn Decoder,
) -> Result<StaticAnalysis, PassStop> {
    let image = ObjectLoader
        .load(bytes, &ResourceBounds::default())
        .unwrap();
    let pass = RecursiveAnalysis::builder()
        .identity(PassIdentity::built_in("test-thunks").unwrap())
        .decoder(decoder)
        .image(&image)
        .bytes(bytes)
        .build();
    let context = precision_fixtures::checked_pass_context(&bounds, pass.resource_declarations());
    pass.run_with_budget(&mut PassBudget::new(&context))
}

fn code_image(code: &[u8]) -> Vec<u8> {
    let mut bytes = small_image();
    bytes[0x200..].fill(0xcc);
    bytes[0x200..0x200 + code.len()].copy_from_slice(code);
    bytes
}

#[test]
fn calls_keep_encoded_targets_and_resolve_chains_to_named_and_ordinal_imports() {
    let bytes = import_thunk_image();
    let image = ObjectLoader
        .load(&bytes, &ResourceBounds::default())
        .unwrap();
    assert_eq!(image.imports()[0].name(), "KERNEL32.dll");
    assert!(matches!(image.imports()[0].symbols()[0].kind(),
        ImportKind::ByName { name, .. } if name == "ExitProcess"));
    assert_eq!(
        image.imports()[0].symbols()[1].kind(),
        &ImportKind::ByOrdinal(7)
    );
    let analysis = analyze(&bytes, ResourceBounds::default()).unwrap();
    assert_eq!(
        analysis
            .functions
            .iter()
            .map(|function| function.entry)
            .collect::<Vec<_>>(),
        [address(0), address(16), address(24)]
    );
    let call = analysis
        .references
        .iter()
        .find(|edge| edge.source == address(0))
        .unwrap();
    assert_eq!(call.target, Some(address(16)));
    let resolution = call.resolution.as_ref().unwrap();
    assert_eq!(resolution.path, [address(16), address(24)]);
    assert_eq!(
        resolution.destination,
        TransferDestination::ImportSlot(address(0x150))
    );
    assert_eq!(analysis.functions[1].thunk.as_ref(), Some(resolution));
    let ordinal = analysis
        .references
        .iter()
        .find(|edge| edge.source == address(5))
        .unwrap();
    assert_eq!(ordinal.target, None);
    assert_eq!(ordinal.pointer_slot, Some(address(0x154)));
    assert_eq!(
        ordinal.resolution.as_ref().unwrap().destination,
        TransferDestination::ImportSlot(address(0x154))
    );
    assert!(
        !analysis
            .functions
            .iter()
            .any(|function| function.entry == address(32))
    );
}

#[test]
fn a_direct_entry_jump_resolves_to_code_without_inventing_a_function_boundary() {
    let analysis = analyze(&code_image(&[0xeb, 0, 0xc3]), ResourceBounds::default()).unwrap();
    assert_eq!(analysis.functions.len(), 1);
    let thunk = analysis.functions[0].thunk.as_ref().unwrap();
    assert_eq!(thunk.path, [address(0)]);
    assert_eq!(thunk.destination, TransferDestination::Code(address(2)));
}

#[test]
fn cycles_preserve_the_unique_jump_path_and_first_repeated_address() {
    let analysis = analyze(
        &code_image(&[0xeb, 0, 0xeb, 0xfc]),
        ResourceBounds::default(),
    )
    .unwrap();
    let thunk = analysis.functions[0].thunk.as_ref().unwrap();
    assert_eq!(thunk.path, [address(0), address(2)]);
    assert_eq!(thunk.destination, TransferDestination::Cycle(address(0)));
}

#[test]
fn register_and_non_import_pointer_jumps_stay_unresolved() {
    for code in [&[0xff, 0xe0][..], &[0xff, 0x25, 0x50, 0x11, 0x40, 0][..]] {
        let analysis = analyze(&code_image(code), ResourceBounds::default()).unwrap();
        let thunk = analysis.functions[0].thunk.as_ref().unwrap();
        assert_eq!(thunk.path, [address(0)]);
        assert_eq!(thunk.destination, TransferDestination::Indirect(address(0)));
    }
}

#[test]
fn truncated_invalid_and_unmapped_destinations_remain_undecoded() {
    for (code, offset) in [
        (&[0xeb, 0, 0xf0, 0x90][..], 2),
        (&[0xe9, 0xfb, 0xff, 0xff, 0x7f][..], 0x8000_0000),
    ] {
        let analysis = analyze(&code_image(code), ResourceBounds::default()).unwrap();
        let thunk = analysis.functions[0].thunk.as_ref().unwrap();
        assert_eq!(
            thunk.destination,
            TransferDestination::Undecoded(address(offset))
        );
        assert!(!analysis.diagnostics.is_empty());
    }
    let mut bytes = code_image(&[0xe9, 0xfa, 1, 0, 0]);
    bytes[0x3ff] = 0x0f;
    let analysis = analyze(&bytes, ResourceBounds::default()).unwrap();
    assert_eq!(
        analysis.functions[0].thunk.as_ref().unwrap().destination,
        TransferDestination::Undecoded(address(0x1ff))
    );
}

#[test]
fn conditional_entries_and_ordinary_functions_are_not_entry_jump_thunks() {
    for code in [
        &[0x75, 1, 0xc3, 0xc3][..],
        &[0xc3][..],
        &[0xff, 0xd0, 0xc3][..],
    ] {
        let analysis = analyze(&code_image(code), ResourceBounds::default()).unwrap();
        assert!(
            analysis
                .functions
                .iter()
                .all(|function| function.thunk.is_none())
        );
    }
}

#[test]
fn thunk_results_are_deterministic_and_resource_bounded() {
    let bytes = import_thunk_image();
    let first = analyze(&bytes, ResourceBounds::default()).unwrap();
    let second = analyze(&bytes, ResourceBounds::default()).unwrap();
    assert_eq!(first.functions, second.functions);
    assert_eq!(first.references, second.references);
    for bounds in [
        ResourceBounds::builder().entry_count(0).build(),
        ResourceBounds::builder().pass_memory_bytes(0).build(),
    ] {
        assert!(matches!(analyze(&bytes, bounds), Err(PassStop::Bound(_))));
    }
    let bounds = ResourceBounds::builder().pass_time_budget_ms(0).build();
    assert!(matches!(
        analyze(&bytes, bounds),
        Err(PassStop::DeadlineReached)
    ));
}

#[test]
fn a_sixteen_bit_memory_transfer_is_not_a_pe32_import_call() {
    let mut bytes = import_thunk_image();
    bytes[0x200..0x208].copy_from_slice(&[0x66, 0xff, 0x15, 0x50, 0x11, 0x40, 0, 0xc3]);
    let analysis = analyze(&bytes, ResourceBounds::default()).unwrap();
    let call = &analysis.references[0];
    assert_eq!(call.pointer_slot, Some(address(0x150)));
    assert_eq!(
        call.resolution.as_ref().unwrap().destination,
        TransferDestination::Indirect(address(0))
    );
}

#[derive(Debug)]
struct SemanticGap;

impl Decoder for SemanticGap {
    fn name(&self) -> &'static str {
        "semantic-gap"
    }

    fn decode(
        &self,
        bytes: &[u8],
        at: VirtualAddress,
    ) -> Result<precision_decoder::DecodedInstruction, precision_decoder::DecodeError> {
        let instruction = IcedDecoder.decode(bytes, at)?;
        if at == address(2) {
            Ok(precision_decoder::DecodedInstruction::builder()
                .typed(
                    precision_decoder::TypedInstruction::builder()
                        .length(instruction.length())
                        .build(),
                )
                .mnemonic(instruction.mnemonic().clone())
                .operands(Vec::new())
                .build())
        } else {
            Ok(instruction)
        }
    }
}

#[test]
fn a_jump_to_presentation_only_code_does_not_claim_a_resolved_code_target() {
    let analysis = analyze_with(
        &code_image(&[0xeb, 0, 0xc3]),
        ResourceBounds::default(),
        &SemanticGap,
    )
    .unwrap();
    assert_eq!(
        analysis.functions[0].thunk.as_ref().unwrap().destination,
        TransferDestination::UnknownSemantics(address(2))
    );
}
