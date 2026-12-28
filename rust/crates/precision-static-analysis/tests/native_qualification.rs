//! Rooted instruction evidence, complete reads and resource admission.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "synthetic binary fixtures and assertions"
)]

use precision_binary_model::{InputIdentity, StageAddress, VirtualAddress};
use precision_claims::{CrossReferenceKind, FactValue, SetExtent};
use precision_decoder::{DecodeError, DecodedInstruction, Decoder};
use precision_decoder_iced_x86::IcedDecoder;
use precision_fixtures::{SMALL_IMAGE_TEXT_ADDRESS, small_image};
use precision_loader::{LoadedImage, Loader};
use precision_loader_object::ObjectLoader;
use precision_pass_host::PassContext;
use precision_resource_bounds::ResourceBounds;
use precision_static_analysis::{
    NativeQualificationError, NativeQualificationRefusal, QualificationRequest, qualify_native,
};
use std::{collections::BTreeSet, error::Error};

#[path = "native_qualification/constants.rs"]
mod constants;

fn address(offset: u64) -> VirtualAddress {
    VirtualAddress::new(SMALL_IMAGE_TEXT_ADDRESS + offset)
}

fn image_with_code(code: &[u8]) -> (Vec<u8>, LoadedImage) {
    let mut bytes = small_image();
    let image = ObjectLoader
        .load(&bytes, &ResourceBounds::default())
        .unwrap();
    let offset = usize::try_from(
        image
            .mapping()
            .runtime_address_to_file_offset(address(0))
            .unwrap()
            .get(),
    )
    .unwrap();
    bytes[offset..].fill(0xcc);
    bytes[offset..offset + code.len()].copy_from_slice(code);
    let image = ObjectLoader
        .load(&bytes, &ResourceBounds::default())
        .unwrap();
    (bytes, image)
}

fn context(bounds: ResourceBounds) -> PassContext {
    precision_fixtures::checked_pass_context(
        &bounds,
        precision_pass_host::PassBudget::resource_declarations(),
    )
}

#[test]
fn caller_candidates_require_independent_reachability_for_automatic_references() {
    use precision_pass_host::{Pass, PassIdentity};
    use precision_static_analysis::{RecursiveAnalysis, SeedOrigin};

    for reachable in [false, true] {
        let mut code = vec![0xcc; 0x40];
        code[0] = 0xc3;
        if reachable {
            code[..5].copy_from_slice(&[0xe9, 0x1b, 0, 0, 0]);
        }
        code[0x20..0x26].copy_from_slice(&[0xa1, 0x30, 0x10, 0x40, 0, 0xc3]);
        let (bytes, image) = image_with_code(&code);
        let candidates = [address(0x20)];
        let known = BTreeSet::new();
        let pass_context = precision_fixtures::checked_pass_context(
            &ResourceBounds::default(),
            RecursiveAnalysis::resource_declarations_for(None),
        );
        let report = RecursiveAnalysis::builder()
            .identity(PassIdentity::built_in("candidate-root-test").unwrap())
            .decoder(&IcedDecoder)
            .image(&image)
            .bytes(&bytes)
            .additional_entries(&candidates)
            .build()
            .run(&pass_context)
            .unwrap()
            .continue_value()
            .unwrap();
        assert!(report.functions.iter().any(|function| {
            function.entry == candidates[0]
                && function
                    .evidence
                    .iter()
                    .any(|seed| seed.origin == SeedOrigin::User)
        }));
        let qualified = qualify_native(
            QualificationRequest::builder()
                .image(&image)
                .bytes(&bytes)
                .decoder(&IcedDecoder)
                .additional_entries(&candidates)
                .no_return_functions(&known)
                .build(),
            &pass_context,
        )
        .unwrap();
        assert_eq!(
            qualified.references().iter().any(|reference| {
                reference.instruction() == candidates[0]
                    && reference.kind() == CrossReferenceKind::Data
            }),
            reachable,
        );
        assert_eq!(
            qualified.refusals().iter().any(|refused| matches!(
                refused,
                NativeQualificationRefusal::UnprovenRoot { address: candidate }
                    if *candidate == candidates[0]
            )),
            !reachable,
        );
    }
}

#[test]
fn mapped_immediates_remain_refused_while_memory_operands_retain_exact_bytes() {
    let code = [0xb8, 0x20, 0x10, 0x40, 0, 0xa1, 0x20, 0x10, 0x40, 0, 0xc3];
    let (bytes, image) = image_with_code(&code);
    let known = BTreeSet::new();
    let qualified = qualify_native(
        QualificationRequest::builder()
            .image(&image)
            .bytes(&bytes)
            .decoder(&IcedDecoder)
            .additional_entries(&[])
            .no_return_functions(&known)
            .build(),
        &context(ResourceBounds::default()),
    )
    .unwrap();
    assert!(qualified.refusals().iter().any(|refused| matches!(
        refused, NativeQualificationRefusal::Immediate { address: source, target }
        if *source == address(0) && *target == address(0x20)
    )));
    assert_eq!(qualified.references().len(), 1);
    let reference = &qualified.references()[0];
    assert_eq!(reference.instruction(), address(5));
    assert_eq!(reference.input(), InputIdentity::of_content(&bytes));
    assert_eq!(reference.bytes(), &code[5..10]);
    assert_eq!(reference.kind(), CrossReferenceKind::Data);
    assert_eq!(
        reference.target(),
        StageAddress::FileImage(
            image
                .mapping()
                .runtime_address_to_file_offset(address(0x20))
                .unwrap(),
        )
    );
}

#[test]
fn direct_calls_retain_open_targets_and_absent_return_reads() {
    let (bytes, image) = image_with_code(&[0xe8, 1, 0, 0, 0, 0xc3, 0xc3]);
    let known = BTreeSet::new();
    let qualified = qualify_native(
        QualificationRequest::builder()
            .image(&image)
            .bytes(&bytes)
            .decoder(&IcedDecoder)
            .additional_entries(&[])
            .no_return_functions(&known)
            .build(),
        &context(ResourceBounds::default()),
    )
    .unwrap();
    assert_eq!(qualified.return_reads(), &[address(6)]);
    assert_eq!(
        qualified
            .return_queries()
            .iter()
            .map(|query| query.selector().clone())
            .collect::<Vec<_>>()
            .as_slice(),
        &[precision_claims::ReadSelector::Fact {
            fact: precision_claims::FactKey::builder()
                .element(precision_claims::Element::new(
                    image.identity(),
                    StageAddress::FileImage(
                        image
                            .mapping()
                            .runtime_address_to_file_offset(address(6))
                            .unwrap(),
                    )
                ))
                .kind(precision_claims::FactKind::NoReturn)
                .build(),
        }]
    );
    let call = qualified
        .references()
        .iter()
        .find(|reference| reference.kind() == CrossReferenceKind::Call)
        .unwrap();
    assert!(call.values().iter().any(|value| matches!(
        value, FactValue::CallTargets { targets } if targets.extent() == SetExtent::Open
    )));
    assert_eq!(
        serde_json::from_slice::<precision_static_analysis::NativeQualification>(
            &serde_json::to_vec(&qualified).unwrap(),
        )
        .unwrap(),
        qualified
    );
}

#[test]
fn unmapped_call_targets_still_retain_the_return_query_and_mapping_cause() {
    let (bytes, image) = image_with_code(&[0xe8, 0, 0x10, 0, 0, 0xc3]);
    let known = BTreeSet::new();
    let qualified = qualify_native(
        QualificationRequest::builder()
            .image(&image)
            .bytes(&bytes)
            .decoder(&IcedDecoder)
            .additional_entries(&[])
            .no_return_functions(&known)
            .build(),
        &context(ResourceBounds::default()),
    )
    .unwrap();
    assert_eq!(qualified.return_reads(), &[address(0x1005)]);
    assert_eq!(
        qualified
            .return_queries()
            .iter()
            .map(|query| query.selector().clone())
            .collect::<Vec<_>>()
            .as_slice(),
        &[precision_claims::ReadSelector::Unmapped {
            input: image.identity(),
            address: address(0x1005),
            mapping: precision_static_analysis::mapping_identity(image.mapping()).unwrap(),
            kind: precision_claims::FactKind::NoReturn,
        }]
    );
    assert_eq!(
        qualified.mapping(),
        precision_static_analysis::mapping_identity(image.mapping()).unwrap()
    );
    assert_eq!(qualified.references(), []);
    let refusal = qualified
        .refusals()
        .iter()
        .find(|refused| matches!(refused, NativeQualificationRefusal::Mapping { .. }))
        .unwrap();
    assert!(refusal.source().is_some());
    assert_eq!(
        serde_json::from_slice::<precision_static_analysis::NativeQualification>(
            &serde_json::to_vec(&qualified).unwrap(),
        )
        .unwrap(),
        qualified
    );
}

#[derive(Debug)]
struct PresentationOnly;

impl Decoder for PresentationOnly {
    fn name(&self) -> &'static str {
        "presentation-only-fixture"
    }
    fn decode(
        &self,
        bytes: &[u8],
        address: VirtualAddress,
    ) -> Result<DecodedInstruction, DecodeError> {
        let instruction = IcedDecoder.decode(bytes, address)?;
        Ok(DecodedInstruction::builder()
            .typed(
                precision_decoder::TypedInstruction::builder()
                    .length(instruction.length())
                    .build(),
            )
            .mnemonic(instruction.mnemonic().clone())
            .operands(instruction.operands().to_vec())
            .address_operands(instruction.address_operands().to_vec())
            .build())
    }
}

#[test]
fn presentation_only_operands_cannot_supply_qualified_instruction_relations() {
    let (bytes, image) = image_with_code(&[0xa1, 0x20, 0x10, 0x40, 0, 0xc3]);
    let known = BTreeSet::new();
    let qualified = qualify_native(
        QualificationRequest::builder()
            .image(&image)
            .bytes(&bytes)
            .decoder(&PresentationOnly)
            .additional_entries(&[])
            .no_return_functions(&known)
            .build(),
        &context(ResourceBounds::default()),
    )
    .unwrap();
    assert_eq!(qualified.references(), []);
    assert!(matches!(
        qualified.refusals(),
        [NativeQualificationRefusal::PresentationOnly { .. }]
    ));
}

#[test]
fn different_input_bytes_cannot_be_attested_under_the_loaded_identity() {
    let (mut bytes, image) = image_with_code(&[0xc3]);
    *bytes.last_mut().unwrap() ^= 1;
    let known = BTreeSet::new();
    assert!(matches!(qualify_native(
        QualificationRequest::builder().image(&image).bytes(&bytes).decoder(&IcedDecoder)
            .additional_entries(&[]).no_return_functions(&known).build(),
        &context(ResourceBounds::default()),
    ), Err(NativeQualificationError::InputMismatch { expected, actual })
        if expected == image.identity() && actual == InputIdentity::of_content(&bytes)));
}

#[test]
fn resource_refusals_never_return_partial_accepted_qualification() {
    let (bytes, image) = image_with_code(&[0xc3]);
    let known = BTreeSet::new();
    for bounds in [
        ResourceBounds::builder().entry_count(0).build(),
        ResourceBounds::builder().queue_length(0).build(),
        ResourceBounds::builder().pass_memory_bytes(0).build(),
        ResourceBounds::builder().pass_time_budget_ms(0).build(),
    ] {
        assert!(matches!(
            qualify_native(
                QualificationRequest::builder()
                    .image(&image)
                    .bytes(&bytes)
                    .decoder(&IcedDecoder)
                    .additional_entries(&[])
                    .no_return_functions(&known)
                    .build(),
                &context(bounds),
            ),
            Err(NativeQualificationError::Pass(_))
        ));
    }
}

fn with_mapping(image: &LoadedImage, mapping: precision_binary_model::StageMapping) -> LoadedImage {
    LoadedImage::builder()
        .identity(image.identity())
        .machine(image.machine())
        .image_base(image.image_base())
        .maybe_entry_point(image.entry_point())
        .sections(image.sections().to_vec())
        .mapping(mapping)
        .imports(image.imports().to_vec())
        .maybe_exports(image.exports().cloned())
        .relocations(image.relocations().to_vec())
        .maybe_tls(image.tls().cloned())
        .maybe_load_configuration(image.load_configuration().cloned())
        .build()
}

fn segment(
    file_start: u64,
    runtime_start: VirtualAddress,
    length: u64,
) -> precision_binary_model::MappedSegment {
    use precision_binary_model::{AddressRange, FileOffset, MappedSegment};
    MappedSegment::builder()
        .file(
            AddressRange::builder()
                .start(FileOffset::new(file_start))
                .length(length)
                .build()
                .unwrap(),
        )
        .runtime(
            AddressRange::builder()
                .start(runtime_start)
                .length(length)
                .build()
                .unwrap(),
        )
        .build()
        .unwrap()
}

#[test]
fn every_instruction_byte_requires_contiguous_mapping_and_matching_file_backing() {
    use precision_binary_model::StageMapping;
    let (bytes, image) = image_with_code(&[0xa1, 0x20, 0x10, 0x40, 0, 0xc3]);
    let start = image
        .mapping()
        .runtime_address_to_file_offset(address(0))
        .unwrap()
        .get();
    let known = BTreeSet::new();
    let cases = [
        (
            StageMapping::new(vec![
                segment(start, address(0), 2),
                segment(start + 3, address(3), 2),
            ])
            .unwrap(),
            0,
        ),
        (
            StageMapping::new(vec![segment(start + 1, address(0), 6)]).unwrap(),
            1,
        ),
        (
            StageMapping::new(vec![segment(
                u64::try_from(bytes.len()).unwrap(),
                address(0),
                6,
            )])
            .unwrap(),
            2,
        ),
    ];
    for (mapping, case) in cases {
        let inconsistent = with_mapping(&image, mapping);
        let qualified = qualify_native(
            QualificationRequest::builder()
                .image(&inconsistent)
                .bytes(&bytes)
                .decoder(&IcedDecoder)
                .additional_entries(&[])
                .no_return_functions(&known)
                .build(),
            &context(ResourceBounds::default()),
        )
        .unwrap();
        assert_eq!(qualified.references(), []);
        match (case, qualified.refusals()) {
            (0, [NativeQualificationRefusal::Mapping { source, .. }]) => assert!(matches!(source,
                precision_binary_model::StageMappingError::RuntimeAddressOutsideMappedRanges { address: missing }
                if *missing == address(2))),
            (1, [NativeQualificationRefusal::BackingMismatch { .. }])
            | (2, [NativeQualificationRefusal::BackingUnavailable { .. }]) => (),
            _ => panic!(
                "unexpected qualification refusal: {:?}",
                qualified.refusals()
            ),
        }
    }
}

#[test]
fn an_output_empty_execution_retains_more_than_256_actual_native_reads() {
    use constants::{
        DIRECT_CALL_BYTES, LARGE_CODE_RAW_BYTES, SECTION_RAW_SIZE_OFFSET,
        SECTION_VIRTUAL_SIZE_OFFSET,
    };
    let mut code = Vec::new();
    for index in 0..300_u64 {
        let next = address((index + 1) * DIRECT_CALL_BYTES);
        let target = address(0x8000 + index);
        code.push(0xe8);
        code.extend(
            i32::try_from(target.get() - next.get())
                .unwrap()
                .to_le_bytes(),
        );
    }
    code.push(0xc3);
    let mut bytes = small_image();
    let image = ObjectLoader
        .load(&bytes, &ResourceBounds::default())
        .unwrap();
    let offset = usize::try_from(
        image
            .mapping()
            .runtime_address_to_file_offset(address(0))
            .unwrap()
            .get(),
    )
    .unwrap();
    bytes.resize(offset + LARGE_CODE_RAW_BYTES, 0xcc);
    bytes[offset..offset + code.len()].copy_from_slice(&code);
    bytes[SECTION_VIRTUAL_SIZE_OFFSET..SECTION_VIRTUAL_SIZE_OFFSET + size_of::<u32>()]
        .copy_from_slice(&u32::try_from(code.len()).unwrap().to_le_bytes());
    bytes[SECTION_RAW_SIZE_OFFSET..SECTION_RAW_SIZE_OFFSET + size_of::<u32>()]
        .copy_from_slice(&u32::try_from(LARGE_CODE_RAW_BYTES).unwrap().to_le_bytes());
    let image = ObjectLoader
        .load(&bytes, &ResourceBounds::default())
        .unwrap();
    let known = BTreeSet::new();
    let qualified = qualify_native(
        QualificationRequest::builder()
            .image(&image)
            .bytes(&bytes)
            .decoder(&IcedDecoder)
            .additional_entries(&[])
            .no_return_functions(&known)
            .build(),
        &context(ResourceBounds::default()),
    )
    .unwrap();
    assert_eq!(qualified.references(), []);
    assert_eq!(qualified.return_reads().len(), 300);
    assert_eq!(qualified.return_queries().len(), 300);
    for index in 0..300_u64 {
        assert!(
            qualified
                .return_queries()
                .iter()
                .any(|query| query.selector()
                    == &precision_claims::ReadSelector::Unmapped {
                        input: image.identity(),
                        address: address(0x8000 + index),
                        mapping: qualified.mapping(),
                        kind: precision_claims::FactKind::NoReturn,
                    })
        );
    }
}
