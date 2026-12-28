//! Exception metadata discovery and funclet evidence across provider and decoder.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "synthetic fixture assertions"
)]

mod support;

#[path = "support/entries.rs"]
mod entries;

use entries::stated_entries;
use precision_binary_model::VirtualAddress;
use precision_decoder_iced_x86::IcedDecoder;
use precision_fixtures::{msvc_exceptions_image, msvc_throw_info_image};
use precision_loader::Loader;
use precision_loader_object::ObjectLoader;
use precision_msvc::{MsvcExceptionError, MsvcMetadataError};
use precision_msvc_pelite::PeliteMsvcMetadata;
use precision_pass_host::{Pass, PassBudget, PassIdentity, PassStop};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use precision_static_analysis::{RecursiveAnalysis, SeedOrigin, StaticAnalysis};

fn analyze(bytes: &[u8]) -> StaticAnalysis {
    run_with_bounds(bytes, ResourceBounds::default()).unwrap()
}

/// Descriptor of the fixture's valid exception function.
const VALID_DESCRIPTOR: u64 = 0x0040_2000;
/// Descriptor of the oversized function, at file offset `OVERSIZED_DESCRIPTOR_OFFSET`.
const OVERSIZED_DESCRIPTOR: u64 = 0x0040_2200;
/// Byte length of one `mov eax, imm32` followed by a `jmp rel32`.
const REGISTRATION_BYTES: usize = 10;
/// File offset of the valid registration: `mov eax, descriptor`, then a jump to the handler.
const VALID_REGISTRATION_OFFSET: usize = 0x260;
/// File offset of the second registration; it names the oversized descriptor.
const OVERSIZED_REGISTRATION_OFFSET: usize = 0x270;
/// File offset of the oversized descriptor, a copy of the valid header.
const OVERSIZED_DESCRIPTOR_OFFSET: usize = 0x600;
/// Byte length of one `FuncInfo` header.
const FUNC_INFO_HEADER_BYTES: usize = 36;
/// File offset of the valid `FuncInfo` header, which the oversized descriptor copies.
const VALID_DESCRIPTOR_OFFSET: usize = 0x400;
/// Byte offset of the unwind-count word within the header.
const UNWIND_COUNT_WORD_OFFSET: usize = 4;
/// Unwind count of the oversized descriptor, far above the declared-structure limit.
const OVERSIZED_UNWIND_COUNT: u32 = 0x0100_0000;
/// Address of the unwind map that the oversized descriptor declares.
const OVERSIZED_UNWIND_TABLE: u64 = 0x0040_2040;
/// Declared-structure-size limit: above every table of the valid function, below the oversized one.
const DECLARED_STRUCTURE_LIMIT_BYTES: u64 = 256;

/// The exception fixture plus a second registration whose descriptor declares an oversized map.
fn image_with_an_oversized_neighbour() -> Vec<u8> {
    let mut bytes = msvc_exceptions_image();
    let header =
        bytes[VALID_DESCRIPTOR_OFFSET..VALID_DESCRIPTOR_OFFSET + FUNC_INFO_HEADER_BYTES].to_vec();
    bytes[OVERSIZED_DESCRIPTOR_OFFSET..OVERSIZED_DESCRIPTOR_OFFSET + FUNC_INFO_HEADER_BYTES]
        .copy_from_slice(&header);
    let count_start = OVERSIZED_DESCRIPTOR_OFFSET + UNWIND_COUNT_WORD_OFFSET;
    bytes[count_start..count_start + 4].copy_from_slice(&OVERSIZED_UNWIND_COUNT.to_le_bytes());
    // mov eax, 0x402200; jmp 0x401000, the handler of the valid registration.
    let registration_end = OVERSIZED_REGISTRATION_OFFSET + REGISTRATION_BYTES;
    bytes[OVERSIZED_REGISTRATION_OFFSET..registration_end]
        .copy_from_slice(&[0xb8, 0x00, 0x22, 0x40, 0x00, 0xe9, 0x86, 0xff, 0xff, 0xff]);
    assert_eq!(bytes[VALID_REGISTRATION_OFFSET], 0xb8);
    bytes
}

fn run_with_bounds(bytes: &[u8], bounds: ResourceBounds) -> Result<StaticAnalysis, PassStop> {
    let image = ObjectLoader
        .load(bytes, &ResourceBounds::default())
        .unwrap();
    let pass = RecursiveAnalysis::builder()
        .identity(PassIdentity::built_in("test-exceptions").unwrap())
        .decoder(&IcedDecoder)
        .msvc_metadata(&PeliteMsvcMetadata)
        .image(&image)
        .bytes(bytes)
        .build();
    let context = precision_fixtures::checked_pass_context(&bounds, pass.resource_declarations());
    pass.run_with_budget(&mut PassBudget::new(&context))
}

#[test]
fn an_oversized_structure_refuses_only_its_item_and_the_pass_continues() {
    let bounds = ResourceBounds::builder()
        .declared_structure_size_bytes(DECLARED_STRUCTURE_LIMIT_BYTES)
        .build();
    let analysis = run_with_bounds(&image_with_an_oversized_neighbour(), bounds).unwrap();
    let functions: Vec<u64> = analysis
        .exception_functions
        .iter()
        .map(|function| function.descriptor.get())
        .collect();
    assert_eq!(functions, [VALID_DESCRIPTOR]);
    let [diagnostic] = analysis.metadata_diagnostics.as_slice() else {
        panic!("exactly one refusal of the oversized descriptor required")
    };
    assert_eq!(diagnostic.address.get(), OVERSIZED_DESCRIPTOR);
    let MsvcMetadataError::DeclaredStructureSize {
        address,
        limit_bytes,
        attempted_bytes,
    } = &diagnostic.cause
    else {
        panic!("declared-structure-size cause required")
    };
    assert_eq!(address.get(), OVERSIZED_UNWIND_TABLE);
    assert_eq!(*limit_bytes, DECLARED_STRUCTURE_LIMIT_BYTES);
    assert!(*attempted_bytes > DECLARED_STRUCTURE_LIMIT_BYTES);
}

#[test]
fn the_report_keeps_each_throw_record_with_its_catchable_types() {
    let analysis = analyze(&msvc_throw_info_image());
    let thrown: Vec<Vec<&str>> = analysis
        .throw_infos
        .iter()
        .map(|record| {
            record
                .catchable_types
                .iter()
                .map(|catchable| catchable.decorated_name.as_str())
                .collect()
        })
        .collect();
    assert_eq!(
        thrown,
        [
            vec![".?AVDerived@@", ".?AVBaseA@@", ".?AVBaseV@@"],
            vec![".H"]
        ]
    );
    let restored: StaticAnalysis =
        serde_json::from_slice(&serde_json::to_vec(&analysis).unwrap()).unwrap();
    assert_eq!(restored.throw_infos, analysis.throw_infos);
}

#[test]
fn a_whole_run_bound_still_stops_the_exception_pass() {
    let bytes = image_with_an_oversized_neighbour();
    assert!(matches!(
        run_with_bounds(
            &bytes,
            ResourceBounds::builder().pass_memory_bytes(0).build()
        ),
        Err(PassStop::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            ..
        }))
    ));
    assert!(matches!(
        run_with_bounds(
            &bytes,
            ResourceBounds::builder().pass_time_budget_ms(0).build()
        ),
        Err(PassStop::DeadlineReached)
    ));
}

#[test]
fn cleanup_and_catch_funclets_are_decoded_with_descriptor_evidence() {
    let bytes = msvc_exceptions_image();
    let analysis = analyze(&bytes);
    assert_eq!(analysis.exception_functions.len(), 1);
    assert!(analysis.metadata_diagnostics.is_empty());
    let metadata = &analysis.exception_functions[0];
    assert_eq!(metadata.registrations.len(), 1);
    assert_eq!(metadata.registrations[0].instruction.get(), 0x0040_1060);
    assert_eq!(metadata.registrations[0].handler.get(), 0x0040_1000);
    assert_eq!(
        stated_entries(&analysis)
            .into_iter()
            .map(VirtualAddress::get)
            .collect::<Vec<_>>(),
        [
            0x0040_1000,
            0x0040_1020,
            0x0040_1030,
            0x0040_1040,
            0x0040_1050
        ]
    );
    for (entry, source) in [
        (0x0040_1020, 0x0040_2040),
        (0x0040_1030, 0x0040_2050),
        (0x0040_1040, 0x0040_2080),
        (0x0040_1050, 0x0040_2090),
    ] {
        let function = analysis
            .functions
            .iter()
            .find(|function| function.entry.get() == entry)
            .unwrap();
        assert!(
            function
                .evidence
                .iter()
                .any(|evidence| evidence.origin == SeedOrigin::CxxException
                    && evidence.source == Some(VirtualAddress::new(source)))
        );
    }
    assert_eq!(
        analyze(&bytes).exception_functions,
        analysis.exception_functions
    );
}

#[test]
fn a_handler_that_code_also_runs_into_stays_an_entry() {
    let mut bytes = precision_fixtures::msvc_exceptions_image();
    // The cleanup at 0x00401030 and the catch at 0x00401040 become increments that run on into the next one.
    bytes[0x230..0x250].fill(0x40);
    let analysis = analyze(&bytes);
    for handler in [0x0040_1030, 0x0040_1040, 0x0040_1050] {
        let function = analysis
            .functions
            .iter()
            .find(|function| function.entry.get() == handler)
            .unwrap();
        assert!(
            function
                .evidence
                .iter()
                .any(|evidence| evidence.origin == SeedOrigin::CxxException),
            "{handler:x}"
        );
    }
}

#[test]
fn an_unregistered_magic_word_and_other_register_assignments_do_not_discover_metadata() {
    let mut bytes = msvc_exceptions_image();
    bytes[0x260] = 0xb9;
    assert_eq!(analyze(&bytes).exception_functions.len(), 0);
    bytes[0x260..0x26a].fill(0xcc);
    assert_eq!(analyze(&bytes).exception_functions.len(), 0);
    bytes[0x260..0x266].copy_from_slice(&[0xb8, 0, 0x20, 0x40, 0, 0xc3]);
    assert_eq!(analyze(&bytes).exception_functions.len(), 0);
}

#[test]
fn duplicate_registrations_merge_and_malformed_descriptors_do_not_abort_the_batch() {
    let mut bytes = msvc_exceptions_image();
    let registration = bytes[0x260..0x26a].to_vec();
    bytes[0x280..0x28a].copy_from_slice(&registration);
    bytes[0x270..0x27a].copy_from_slice(&[0xb8, 0, 0x22, 0x40, 0, 0xe9, 0x86, 0xff, 0xff, 0xff]);
    bytes[0x600..0x604].copy_from_slice(&0x1993_0522_u32.to_le_bytes());
    bytes[0x604..0x608].copy_from_slice(&(-1_i32).to_le_bytes());
    let analysis = analyze(&bytes);
    assert_eq!(analysis.exception_functions.len(), 1);
    assert_eq!(
        analysis.exception_functions[0]
            .registrations
            .iter()
            .map(|registration| registration.instruction.get())
            .collect::<Vec<_>>(),
        [0x0040_1060, 0x0040_1080]
    );
    assert_eq!(analysis.metadata_diagnostics.len(), 1);
    assert!(matches!(
        analysis.metadata_diagnostics[0].cause,
        MsvcMetadataError::Exception(MsvcExceptionError::NegativeCount { count: -1, .. })
    ));
    assert_eq!(stated_entries(&analysis).len(), 5);
    let restored = support::assert_native_report_round_trip(&analysis).unwrap();
    assert!(matches!(
        restored.metadata_diagnostics[0].cause,
        MsvcMetadataError::Exception(MsvcExceptionError::NegativeCount { count: -1, .. })
    ));
}

#[test]
fn expected_type_list_handler_words_are_preserved_without_code_seeds() {
    let mut bytes = msvc_exceptions_image();
    bytes[0x4dc..0x4e0].copy_from_slice(&0x0040_1070_u32.to_le_bytes());
    bytes[0x270] = 0xc3;
    let analysis = analyze(&bytes);
    assert_eq!(
        analysis.exception_functions[0]
            .specification
            .as_ref()
            .unwrap()
            .types[0]
            .handler
            .unwrap()
            .get(),
        0x0040_1070
    );
    assert!(
        analysis
            .functions
            .iter()
            .filter(|function| function.entry.get() == 0x0040_1070)
            .flat_map(|function| &function.evidence)
            .all(|evidence| evidence.origin != SeedOrigin::CxxException)
    );
}
