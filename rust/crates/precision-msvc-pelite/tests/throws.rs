//! `_ThrowInfo`, `CatchableTypeArray` and `CatchableType` recovery over synthetic PE32 bytes.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "synthetic metadata assertions"
)]

use precision_fixtures::{msvc_exceptions_image, msvc_rtti_image, msvc_throw_info_image};
use precision_loader::Loader;
use precision_loader_object::ObjectLoader;
use precision_msvc::{MsvcMetadata, MsvcMetadataError, MsvcMetadataRecovery};
use precision_msvc_pelite::{PeliteMsvcMetadata, recover_throw_information};
use precision_pass_host::{PassBudget, PassStop};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

/// Address of the record that throws the class object.
const CLASS_THROW: u64 = 0x0040_2240;
/// Address of the record that throws the `int`.
const INT_THROW: u64 = 0x0040_2250;

fn run(bytes: &[u8], bounds: ResourceBounds) -> Result<MsvcMetadataRecovery, PassStop> {
    let image = ObjectLoader
        .load(bytes, &ResourceBounds::default())
        .unwrap();
    let context = precision_fixtures::checked_pass_context(
        &bounds,
        PeliteMsvcMetadata.resource_declarations(),
    );
    recover_throw_information(&image, bytes, &mut PassBudget::new(&context))
}

fn recovered(bytes: &[u8]) -> MsvcMetadataRecovery {
    run(bytes, ResourceBounds::default()).unwrap()
}

/// Writes one little-endian word at `offset` of the file.
fn put(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

/// The image with throw records, its class record naming an array of `entries` entries.
///
/// Every entry names one catchable type whose type name has no terminator.
fn image_with_a_repeated_refused_entry(entries: u32) -> Vec<u8> {
    let mut bytes = msvc_throw_info_image();
    put(&mut bytes, 0x64c, 0x0040_2320);
    put(&mut bytes, 0x720, entries);
    for index in 0..entries as usize {
        put(&mut bytes, 0x724 + index * 4, 0x0040_23c8);
    }
    for (index, word) in [0, 0x0040_23f0, 0, u32::MAX, 0, 16, 0]
        .into_iter()
        .enumerate()
    {
        put(&mut bytes, 0x7c8 + index * 4, word);
    }
    bytes[0x7f8..0x800].copy_from_slice(b".?AVAAAA");
    bytes
}

/// The image with throw records and `records` more, all naming one array of `entries` entries for `int`.
fn image_with_a_shared_array(records: usize, entries: u32) -> Vec<u8> {
    let mut bytes = msvc_throw_info_image();
    put(&mut bytes, 0x720, entries);
    for index in 0..entries as usize {
        put(&mut bytes, 0x724 + index * 4, 0x0040_2300);
    }
    for record in 0..records {
        put(&mut bytes, 0x770 + record * 16 + 12, 0x0040_2320);
    }
    bytes
}

/// An image whose code holds four adjacent code addresses, the last one of which leads to a count and,
/// after three words that name nothing, to one catchable type with a dotted name.
fn image_with_a_jump_table_that_reads_as_a_record() -> Vec<u8> {
    let mut bytes = msvc_rtti_image();
    for (index, word) in [0x0040_1000, 0x0040_1020, 0x0040_1030, 0x0040_1180]
        .into_iter()
        .enumerate()
    {
        put(&mut bytes, 0x300 + index * 4, word);
    }
    put(&mut bytes, 0x380, 4);
    put(&mut bytes, 0x390, 0x0040_1194);
    put(&mut bytes, 0x398, 0x0040_20a0);
    bytes
}

fn names(recovery: &MsvcMetadataRecovery, record: usize) -> Vec<&str> {
    recovery.throw_infos[record]
        .catchable_types
        .iter()
        .map(|catchable| catchable.decorated_name.as_str())
        .collect()
}

#[test]
fn each_throw_record_is_read_with_its_catchable_types_tied_to_their_type_descriptors() {
    let recovery = recovered(&msvc_throw_info_image());
    assert_eq!(recovery.diagnostics.len(), 0);
    assert_eq!(recovery.throw_infos.len(), 2);
    let class = &recovery.throw_infos[0];
    assert_eq!(class.descriptor.get(), CLASS_THROW);
    assert_eq!(class.attributes, 1);
    assert_eq!(class.destructor.unwrap().get(), 0x0040_1040);
    assert_eq!(class.forward_compat, None);
    assert_eq!(class.catchable_type_array.get(), 0x0040_2260);
    assert_eq!(class.declared_catchable_types, 3);
    assert_eq!(
        names(&recovery, 0),
        [".?AVDerived@@", ".?AVBaseA@@", ".?AVBaseV@@"]
    );
    let thrown = &class.catchable_types[0];
    assert_eq!(thrown.type_descriptor.get(), 0x0040_2080);
    assert_eq!(thrown.size_or_offset, 16);
    assert_eq!(thrown.copy_function.unwrap().get(), 0x0040_1050);
    let virtual_base = &class.catchable_types[2];
    assert_eq!(virtual_base.properties, 4);
    assert_eq!(virtual_base.copy_function, None);
    assert_eq!(virtual_base.displacement.member_offset, 4);
    assert_eq!(virtual_base.displacement.vbtable_pointer_offset, 8);
    assert_eq!(virtual_base.displacement.vbtable_entry_offset, 4);
    let scalar = &recovery.throw_infos[1];
    assert_eq!(scalar.descriptor.get(), INT_THROW);
    assert_eq!(scalar.destructor, None);
    assert_eq!(names(&recovery, 1), [".H"]);
}

#[test]
fn the_provider_reports_the_throw_records_beside_the_classes() {
    let bytes = msvc_throw_info_image();
    let image = ObjectLoader
        .load(&bytes, &ResourceBounds::default())
        .unwrap();
    let context = precision_fixtures::checked_pass_context(
        &ResourceBounds::default(),
        PeliteMsvcMetadata.resource_declarations(),
    );
    let recovery = PeliteMsvcMetadata
        .recover(&image, &bytes, &mut PassBudget::new(&context))
        .unwrap();
    assert_eq!(recovery.classes.len(), 1);
    assert_eq!(recovery.throw_infos, recovered(&bytes).throw_infos);
}

#[test]
fn a_defective_catchable_type_is_refused_alone_and_the_others_stay() {
    let mut bytes = msvc_throw_info_image();
    // The type descriptor pointer of the second catchable type names unmapped bytes.
    put(&mut bytes, 0x690, 0x0040_2ff0);
    let recovery = recovered(&bytes);
    assert_eq!(recovery.throw_infos.len(), 2);
    assert_eq!(recovery.throw_infos[0].declared_catchable_types, 3);
    assert_eq!(names(&recovery, 0), [".?AVDerived@@", ".?AVBaseV@@"]);
    let [diagnostic] = recovery.diagnostics.as_slice() else {
        panic!("one refusal of the defective catchable type required")
    };
    assert_eq!(diagnostic.address.get(), 0x0040_228c);
    assert!(matches!(
        diagnostic.cause,
        MsvcMetadataError::Unmapped { .. }
    ));
}

#[test]
fn an_oversized_catchable_type_array_refuses_its_record_alone() {
    let mut bytes = msvc_throw_info_image();
    put(&mut bytes, 0x660, 0x0100_0000);
    let recovery = run(
        &bytes,
        ResourceBounds::builder()
            .declared_structure_size_bytes(256)
            .build(),
    )
    .unwrap();
    let [record] = recovery.throw_infos.as_slice() else {
        panic!("the other record required")
    };
    assert_eq!(record.descriptor.get(), INT_THROW);
    let [diagnostic] = recovery.diagnostics.as_slice() else {
        panic!("one refusal of the oversized array required")
    };
    assert_eq!(diagnostic.address.get(), CLASS_THROW);
    assert!(matches!(
        diagnostic.cause,
        MsvcMetadataError::DeclaredStructureSize {
            limit_bytes: 256,
            attempted_bytes: 0x0400_0000,
            ..
        }
    ));
}

#[test]
fn whole_run_bounds_stop_the_throw_record_scan() {
    let bytes = msvc_throw_info_image();
    for bounds in [
        ResourceBounds::builder().entry_count(1).build(),
        ResourceBounds::builder().pass_memory_bytes(0).build(),
        ResourceBounds::builder().pass_time_budget_ms(0).build(),
    ] {
        assert!(run(&bytes, bounds).is_err());
    }
}

#[test]
fn the_tail_of_a_funcinfo_with_an_expected_type_list_is_not_a_throw_record() {
    let mut bytes = msvc_exceptions_image();
    // No try block: the words from the try map pointer on are zero, zero, zero and the expected-type list.
    put(&mut bytes, 0x40c, 0);
    put(&mut bytes, 0x410, 0);
    assert_eq!(recovered(&bytes).throw_infos.len(), 0);
    // With a try block, the same words read as a record whose attributes are the try map pointer.
    assert_eq!(recovered(&msvc_exceptions_image()).throw_infos.len(), 0);
}

#[test]
fn a_funcinfo_signature_that_no_expected_type_list_follows_hides_no_throw_record() {
    let mut bytes = msvc_throw_info_image();
    // The first generation has no expected-type list: its signature alone, sixteen bytes before a record.
    put(&mut bytes, 0x630, 0x1993_0520);
    let recovery = recovered(&bytes);
    assert_eq!(recovery.throw_infos.len(), 2);
    assert_eq!(recovery.diagnostics.len(), 0);
}

#[test]
fn a_signature_without_a_funcinfo_behind_it_hides_no_throw_record() {
    let mut bytes = msvc_throw_info_image();
    put(&mut bytes, 0x630, 0x1993_0522);
    // A negative state count: no `FuncInfo` reads from these words.
    put(&mut bytes, 0x634, u32::MAX);
    let recovery = recovered(&bytes);
    assert_eq!(recovery.throw_infos.len(), 2);
    assert_eq!(recovery.diagnostics.len(), 0);
}

#[test]
fn a_defective_first_catchable_type_is_refused_alone_and_the_record_stays() {
    let mut bytes = msvc_throw_info_image();
    put(&mut bytes, 0x674, 0x0040_2ff0);
    let recovery = recovered(&bytes);
    assert_eq!(recovery.throw_infos.len(), 2);
    assert_eq!(recovery.throw_infos[0].declared_catchable_types, 3);
    assert_eq!(names(&recovery, 0), [".?AVBaseA@@", ".?AVBaseV@@"]);
    let [diagnostic] = recovery.diagnostics.as_slice() else {
        panic!("one refusal of the first catchable type required")
    };
    assert_eq!(diagnostic.address.get(), 0x0040_2270);
    assert!(matches!(
        diagnostic.cause,
        MsvcMetadataError::Unmapped { .. }
    ));
}

#[test]
fn a_jump_table_whose_fourth_word_leads_to_a_type_name_is_no_throw_record() {
    let bytes = image_with_a_jump_table_that_reads_as_a_record();
    // Words that are no record spend no entry of the run.
    let recovery = run(&bytes, ResourceBounds::builder().entry_count(0).build()).unwrap();
    assert_eq!(recovery.throw_infos.len(), 0);
    assert_eq!(recovery.diagnostics.len(), 0);
}

#[test]
fn a_record_that_no_code_pushes_needs_a_first_entry_that_reads() {
    let mut bytes = msvc_throw_info_image();
    bytes[0x260..0x270].fill(0xcc);
    put(&mut bytes, 0x674, 0x0040_2ff0);
    let recovery = recovered(&bytes);
    let [record] = recovery.throw_infos.as_slice() else {
        panic!("the record of the `int` alone required")
    };
    assert_eq!(record.descriptor.get(), INT_THROW);
    assert_eq!(recovery.diagnostics.len(), 0);
}

#[test]
fn a_pushed_record_whose_first_entry_does_not_read_needs_an_array_that_fits_its_section() {
    let mut bytes = msvc_throw_info_image();
    put(&mut bytes, 0x674, 0x0040_2ff0);
    put(&mut bytes, 0x660, 0x0100_0000);
    let recovery = recovered(&bytes);
    let [record] = recovery.throw_infos.as_slice() else {
        panic!("the record of the `int` alone required")
    };
    assert_eq!(record.descriptor.get(), INT_THROW);
    assert_eq!(recovery.diagnostics.len(), 0);
}

#[test]
fn a_pushed_table_of_initializers_is_no_throw_record() {
    let mut bytes = image_with_a_jump_table_that_reads_as_a_record();
    // Start-up code pushes the start of its initializer table, whose first word is null.
    put(&mut bytes, 0x300, 0);
    bytes[0x260..0x266].copy_from_slice(&[0x68, 0x00, 0x11, 0x40, 0x00, 0xc3]);
    let recovery = recovered(&bytes);
    assert_eq!(recovery.throw_infos.len(), 0);
    assert_eq!(recovery.diagnostics.len(), 0);
}

#[test]
fn a_pushed_record_whose_first_entry_does_not_read_needs_every_other_entry() {
    let mut bytes = msvc_throw_info_image();
    put(&mut bytes, 0x674, 0x0040_2ff0);
    put(&mut bytes, 0x690, 0x0040_2ff0);
    let recovery = recovered(&bytes);
    let [record] = recovery.throw_infos.as_slice() else {
        panic!("the record of the `int` alone required")
    };
    assert_eq!(record.descriptor.get(), INT_THROW);
    assert_eq!(recovery.diagnostics.len(), 0);
}

#[test]
fn a_dot_without_a_type_code_names_no_type() {
    let mut bytes = msvc_throw_info_image();
    // The name of the `int` becomes a lone dot, as the start of a wide string reads.
    bytes[0x6e9] = 0;
    let recovery = recovered(&bytes);
    let [record] = recovery.throw_infos.as_slice() else {
        panic!("the record of the class alone required")
    };
    assert_eq!(record.descriptor.get(), CLASS_THROW);
    assert_eq!(recovery.diagnostics.len(), 0);
}

#[test]
fn a_record_with_an_array_beyond_its_section_needs_the_push() {
    let mut bytes = msvc_throw_info_image();
    bytes[0x260..0x270].fill(0xcc);
    put(&mut bytes, 0x660, 0x0100_0000);
    let recovery = recovered(&bytes);
    let [record] = recovery.throw_infos.as_slice() else {
        panic!("the record of the `int` alone required")
    };
    assert_eq!(record.descriptor.get(), INT_THROW);
    assert_eq!(recovery.diagnostics.len(), 0);
}

#[test]
fn every_declared_entry_is_charged_before_it_is_read() {
    let bytes = image_with_a_repeated_refused_entry(40);
    assert!(matches!(
        run(&bytes, ResourceBounds::builder().entry_count(20).build()),
        Err(PassStop::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::EntryCount,
            ..
        }))
    ));
    let recovery = recovered(&bytes);
    assert_eq!(recovery.throw_infos[0].declared_catchable_types, 40);
    assert_eq!(recovery.throw_infos[0].catchable_types.len(), 0);
    let [diagnostic] = recovery.diagnostics.as_slice() else {
        panic!("one refusal of the repeated catchable type required")
    };
    assert_eq!(diagnostic.address.get(), 0x0040_23c8);
    assert!(matches!(
        diagnostic.cause,
        MsvcMetadataError::UnterminatedName { .. }
    ));
}

#[test]
fn an_array_that_several_records_share_is_charged_for_one_reading() {
    let bytes = image_with_a_shared_array(8, 16);
    // Below the 128 entries that reading the array once for each record would charge.
    let recovery = run(&bytes, ResourceBounds::builder().entry_count(100).build()).unwrap();
    assert_eq!(recovery.throw_infos.len(), 10);
    for record in &recovery.throw_infos[2..] {
        assert_eq!(record.declared_catchable_types, 16);
        assert_eq!(record.catchable_types.len(), 16);
    }
}
