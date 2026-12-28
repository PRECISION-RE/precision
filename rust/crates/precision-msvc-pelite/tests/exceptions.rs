//! Versioned PE32 C++ exception metadata, exact map spans and structural refusals.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "synthetic fixture assertions"
)]
use precision_binary_model::VirtualAddress;
use precision_cpp::ExceptionVersion;
use precision_fixtures::msvc_exceptions_image;
use precision_loader::Loader;
use precision_loader_object::ObjectLoader;
use precision_msvc::{MsvcExceptionError, MsvcMetadataError, MsvcRecoveryError};
use precision_msvc_pelite::recover_exception_function;
use precision_pass_host::PassBudget;
use precision_resource_bounds::ResourceBounds;
/// The address of the function whose exception record the fixture image holds.
const FUNCTION_ADDRESS: u64 = 0x0040_2000;
/// Upper bound of the byte search of the minimal entry count.
const SEARCH_BOUND: u64 = 1024;

fn run(
    bytes: &[u8],
    address: u64,
    bounds: ResourceBounds,
) -> Result<precision_cpp::ExceptionFunction, MsvcRecoveryError> {
    let image = ObjectLoader
        .load(bytes, &ResourceBounds::default())
        .unwrap();
    let context = precision_fixtures::checked_pass_context(
        &bounds,
        precision_msvc::MsvcMetadata::resource_declarations(
            &precision_msvc_pelite::PeliteMsvcMetadata,
        ),
    );
    recover_exception_function(
        &image,
        bytes,
        VirtualAddress::new(address),
        &mut PassBudget::new(&context),
    )
}

#[test]
fn unwind_try_catch_and_expected_types_preserve_the_encoded_evidence() {
    let recovered = run(
        &msvc_exceptions_image(),
        FUNCTION_ADDRESS,
        ResourceBounds::default(),
    )
    .unwrap();
    assert_eq!(recovered.version, ExceptionVersion::Vc8);
    assert_eq!(recovered.bbt_flags, 5);
    assert_eq!(recovered.flags, Some(1));
    assert_eq!(recovered.state_count, 3);
    assert_eq!(recovered.unwind.len(), 3);
    assert_eq!(recovered.unwind[0].to_state.get(), -1);
    assert_eq!(recovered.unwind[1].state.get(), 1);
    assert_eq!(recovered.unwind[1].action, None);
    assert_eq!(recovered.unwind[2].action.unwrap().get(), 0x0040_1030);
    assert_eq!(recovered.tries.len(), 1);
    let region = &recovered.tries[0];
    assert_eq!(
        (region.low.get(), region.high.get(), region.catch_high.get()),
        (0, 1, 2)
    );
    assert_eq!(region.catches.len(), 2);
    assert_eq!(
        region.catches[0].decorated_name.as_ref().unwrap().as_str(),
        ".H"
    );
    assert_eq!(region.catches[0].adjectives, 9);
    assert_eq!(region.catches[0].object_displacement, -12);
    assert_eq!(region.catches[0].handler.unwrap().get(), 0x0040_1040);
    assert_eq!(region.catches[1].type_descriptor, None);
    assert_eq!(region.catches[1].decorated_name, None);
    let specification = recovered.specification.as_ref().unwrap();
    assert_eq!(specification.types.len(), 1);
    assert_eq!(specification.types[0].handler, None);
    let encoded = serde_json::to_vec(&recovered).unwrap();
    let decoded: precision_cpp::ExceptionFunction = serde_json::from_slice(&encoded).unwrap();
    assert_eq!(decoded, recovered);
}

#[test]
fn legacy_headers_end_at_the_mapping_boundary_without_reading_newer_fields() {
    for (magic, length, version) in [
        (0x1993_0520_u32, 28, ExceptionVersion::Vc6),
        (0x1993_0521, 32, ExceptionVersion::Vc7),
    ] {
        let mut bytes = msvc_exceptions_image();
        let start = 0x800 - length;
        let header = bytes[0x400..0x400 + length].to_vec();
        bytes[start..0x800].copy_from_slice(&header);
        bytes[start..start + 4].copy_from_slice(&magic.to_le_bytes());
        let recovered = run(
            &bytes,
            FUNCTION_ADDRESS + (start - 0x400) as u64,
            ResourceBounds::default(),
        )
        .unwrap();
        assert_eq!(recovered.version, version);
        assert_eq!(recovered.flags, None);
        assert_eq!(
            recovered.specification.is_some(),
            version == ExceptionVersion::Vc7
        );
    }
}

#[test]
fn negative_counts_state_ranges_and_non_decreasing_unwind_are_distinct_refusals() {
    let mut bytes = msvc_exceptions_image();
    bytes[0x404..0x408].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(
        run(&bytes, FUNCTION_ADDRESS, ResourceBounds::default()),
        Err(MsvcRecoveryError::Metadata(MsvcMetadataError::Exception(
            MsvcExceptionError::NegativeCount { count: -1, .. }
        )))
    ));
    let mut bytes = msvc_exceptions_image();
    bytes[0x440..0x444].copy_from_slice(&3_u32.to_le_bytes());
    assert!(matches!(
        run(&bytes, FUNCTION_ADDRESS, ResourceBounds::default()),
        Err(MsvcRecoveryError::Metadata(MsvcMetadataError::Exception(
            MsvcExceptionError::StateRange {
                state: 3,
                count: 3,
                ..
            }
        )))
    ));
    bytes[0x440..0x444].copy_from_slice(&0_u32.to_le_bytes());
    assert!(matches!(
        run(&bytes, FUNCTION_ADDRESS, ResourceBounds::default()),
        Err(MsvcRecoveryError::Metadata(MsvcMetadataError::Exception(
            MsvcExceptionError::UnwindOrder {
                state: 0,
                to_state: 0,
                ..
            }
        )))
    ));
}

#[test]
fn unordered_try_regions_and_negative_handler_counts_are_refused() {
    let mut bytes = msvc_exceptions_image();
    bytes[0x460..0x464].copy_from_slice(&2_u32.to_le_bytes());
    assert!(matches!(
        run(&bytes, FUNCTION_ADDRESS, ResourceBounds::default()),
        Err(MsvcRecoveryError::Metadata(MsvcMetadataError::Exception(
            MsvcExceptionError::TryRange {
                low: 2,
                high: 1,
                ..
            }
        )))
    ));
    let mut bytes = msvc_exceptions_image();
    bytes[0x46c..0x470].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(
        run(&bytes, FUNCTION_ADDRESS, ResourceBounds::default()),
        Err(MsvcRecoveryError::Metadata(MsvcMetadataError::Exception(
            MsvcExceptionError::NegativeCount { count: -1, .. }
        )))
    ));
}

#[test]
fn truncated_maps_and_resource_limits_stop_before_unbounded_allocation() {
    let mut bytes = msvc_exceptions_image();
    bytes[0x408..0x40c].copy_from_slice(&0x0040_23f8_u32.to_le_bytes());
    assert!(matches!(
        run(&bytes, FUNCTION_ADDRESS, ResourceBounds::default()),
        Err(MsvcRecoveryError::Metadata(MsvcMetadataError::Unmapped {
            bytes: 24,
            ..
        }))
    ));
    for bounds in [
        ResourceBounds::builder().entry_count(1).build(),
        ResourceBounds::builder().pass_memory_bytes(0).build(),
        ResourceBounds::builder().pass_time_budget_ms(0).build(),
    ] {
        assert!(matches!(
            run(&msvc_exceptions_image(), FUNCTION_ADDRESS, bounds),
            Err(MsvcRecoveryError::Stop(_))
        ));
    }
}

#[test]
fn unsupported_signature_and_machine_are_typed_and_reserved_ip_fields_are_preserved() {
    let mut bytes = msvc_exceptions_image();
    bytes[0x400..0x404].copy_from_slice(&0x1993_0523_u32.to_le_bytes());
    assert!(matches!(
        run(&bytes, FUNCTION_ADDRESS, ResourceBounds::default()),
        Err(MsvcRecoveryError::Metadata(MsvcMetadataError::Exception(
            MsvcExceptionError::Signature { magic: 0x1993_0523 }
        )))
    ));
    let mut bytes = msvc_exceptions_image();
    bytes[0x414..0x418].copy_from_slice(&7_u32.to_le_bytes());
    bytes[0x418..0x41c].copy_from_slice(&0x1234_u32.to_le_bytes());
    let recovered = run(&bytes, FUNCTION_ADDRESS, ResourceBounds::default()).unwrap();
    assert_eq!(recovered.ip_map_count, 7);
    assert_eq!(recovered.ip_map.unwrap().get(), 0x1234);
    bytes[0x84..0x86].copy_from_slice(&0x8664_u16.to_le_bytes());
    assert!(matches!(
        run(&bytes, FUNCTION_ADDRESS, ResourceBounds::default()),
        Err(MsvcRecoveryError::Metadata(MsvcMetadataError::Exception(
            MsvcExceptionError::UnsupportedMachine { machine: 0x8664 }
        )))
    ));
}

/// The smallest entry count with which the recovery of the fixture function is admitted.
fn minimal_entry_count(bytes: &[u8]) -> u64 {
    let (mut low, mut high) = (0_u64, SEARCH_BOUND);
    while low < high {
        let middle = low + (high - low) / 2;
        let bounds = ResourceBounds::builder().entry_count(middle).build();
        if run(bytes, FUNCTION_ADDRESS, bounds).is_ok() {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    low
}

#[test]
fn every_published_exception_record_is_charged_to_the_budget() {
    let bytes = msvc_exceptions_image();
    let recovered = run(&bytes, FUNCTION_ADDRESS, ResourceBounds::default()).unwrap();
    let catches: usize = recovered
        .tries
        .iter()
        .map(|region| region.catches.len())
        .sum();
    let published =
        u64::try_from(recovered.unwind.len() + recovered.tries.len() + catches).unwrap();
    // Each published record is charged next to the intermediate record it is built from.
    assert!(
        minimal_entry_count(&bytes) >= 2 * published,
        "the {published} published records are charged beside their intermediate records"
    );
}

#[test]
fn a_null_unwind_map_with_entries_is_an_unlinked_table_at_its_field() {
    let mut bytes = msvc_exceptions_image();
    bytes[0x408..0x40c].copy_from_slice(&0_u32.to_le_bytes());
    assert!(matches!(
        run(&bytes, FUNCTION_ADDRESS, ResourceBounds::default()),
        Err(MsvcRecoveryError::Metadata(MsvcMetadataError::Exception(
            MsvcExceptionError::UnlinkedTable { address }
        ))) if address == VirtualAddress::new(0x0040_2008)
    ));
}

#[test]
fn an_unwind_map_inside_an_executable_section_decodes_like_any_mapped_bytes() {
    const UNWIND_MAP_FIELD: usize = 0x408;
    const TEXT_FILE_OFFSET: usize = 0x200;
    const RDATA_UNWIND_MAP_FILE_OFFSET: usize = 0x440;
    const TEXT_UNWIND_MAP_FILE_OFFSET: usize = 0x280;
    const UNWIND_MAP_BYTES: usize = 24;
    let original = msvc_exceptions_image();
    let mut bytes = original.clone();
    bytes.copy_within(
        RDATA_UNWIND_MAP_FILE_OFFSET..RDATA_UNWIND_MAP_FILE_OFFSET + UNWIND_MAP_BYTES,
        TEXT_UNWIND_MAP_FILE_OFFSET,
    );
    let text_map = 0x0040_1000
        + u32::try_from(TEXT_UNWIND_MAP_FILE_OFFSET - TEXT_FILE_OFFSET).unwrap_or_default();
    bytes[UNWIND_MAP_FIELD..UNWIND_MAP_FIELD + 4].copy_from_slice(&text_map.to_le_bytes());

    let decoded = run(&bytes, FUNCTION_ADDRESS, ResourceBounds::default()).unwrap();
    let reference = run(&original, FUNCTION_ADDRESS, ResourceBounds::default()).unwrap();

    assert_eq!(
        decoded.unwind_map,
        Some(VirtualAddress::new(u64::from(text_map)))
    );
    let states = |function: &precision_cpp::ExceptionFunction| {
        function
            .unwind
            .iter()
            .map(|record| (record.state, record.to_state))
            .collect::<Vec<_>>()
    };
    assert_eq!(states(&decoded), states(&reference));
    assert_eq!(decoded.unwind.len(), 3);
}
