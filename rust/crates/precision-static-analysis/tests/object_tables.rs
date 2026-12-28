//! No-RTTI virtual table hypotheses, uncertain store boundaries and bounded recovery.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "synthetic fixture assertions"
)]

#[path = "support/entries.rs"]
mod entries;

use entries::stated_entries;
use precision_binary_model::VirtualAddress;
use precision_cpp::{VirtualPointerWriteOrigin, VirtualTableBoundary};
use precision_decoder_iced_x86::IcedDecoder;
use precision_fixtures::{msvc_object_tables_image, msvc_rtti_image};
use precision_loader::Loader;
use precision_loader_object::ObjectLoader;
use precision_msvc_pelite::PeliteMsvcMetadata;
use precision_pass_host::{Pass, PassBudget, PassIdentity, PassStop};
use precision_resource_bounds::ResourceBounds;
use precision_static_analysis::{RecursiveAnalysis, StaticAnalysis};

fn run(bytes: &[u8], bounds: ResourceBounds) -> Result<StaticAnalysis, PassStop> {
    let image = ObjectLoader
        .load(bytes, &ResourceBounds::default())
        .unwrap();
    let pass = RecursiveAnalysis::builder()
        .identity(PassIdentity::built_in("object-table-test").unwrap())
        .decoder(&IcedDecoder)
        .msvc_metadata(&PeliteMsvcMetadata)
        .image(&image)
        .bytes(bytes)
        .build();
    let context = precision_fixtures::checked_pass_context(&bounds, pass.resource_declarations());
    pass.run_with_budget(&mut PassBudget::new(&context))
}

#[test]
fn unrooted_object_stores_discover_methods_without_inventing_class_or_store_function_entries() {
    // Neither store ends its code, so its bytes are no routine that the recovery could find.
    let mut bytes = msvc_object_tables_image();
    bytes[0x256] = 0xcc;
    bytes[0x267] = 0xcc;
    let recovered = run(&bytes, ResourceBounds::default()).unwrap();
    assert_eq!(
        stated_entries(&recovered)
            .into_iter()
            .map(VirtualAddress::get)
            .collect::<Vec<_>>(),
        [0x0040_1000, 0x0040_1020, 0x0040_1030, 0x0040_1040]
    );
    assert_eq!(recovered.classes.len(), 0);
    assert_eq!(recovered.virtual_tables.len(), 2);
    assert_eq!(recovered.metadata_diagnostics.len(), 0);
    assert_eq!(recovered.functions[1].evidence.len(), 2);
    let first = &recovered.virtual_tables[0];
    assert_eq!(first.methods.len(), 3);
    assert!(first.rtti.is_none());
    assert_eq!(
        first.boundary,
        VirtualTableBoundary::FollowingTable {
            slot: VirtualAddress::new(0x0040_220c)
        }
    );
    assert_eq!(first.object_writes[0].instruction.get(), 0x0040_1050);
    assert_eq!(
        first.object_writes[0].origin,
        VirtualPointerWriteOrigin::ByteScan
    );
    assert_eq!(recovered.virtual_tables[1].methods.len(), 1);
    assert_eq!(recovered.virtual_tables[1].object_writes[0].displacement, 8);
}

#[test]
fn rooted_writes_are_distinguished_from_unanchored_byte_candidates() {
    let mut bytes = msvc_object_tables_image();
    bytes[0x200..0x207].copy_from_slice(&[0xc7, 0x01, 0, 0x22, 0x40, 0, 0xc3]);
    // The store at 0x401050 does not end its code, so its bytes are no routine.
    bytes[0x256] = 0xcc;
    let recovered = run(&bytes, ResourceBounds::default()).unwrap();
    let writes = &recovered.virtual_tables[0].object_writes;
    assert_eq!(writes.len(), 2);
    assert_eq!(writes[0].instruction.get(), 0x0040_1000);
    assert_eq!(writes[0].origin, VirtualPointerWriteOrigin::ControlFlow);
    assert_eq!(writes[1].origin, VirtualPointerWriteOrigin::ByteScan);
}

#[test]
fn reached_non_executable_stores_discover_methods_and_split_adjacent_tables() {
    let mut bytes = msvc_object_tables_image();
    bytes[0x250..0x268].fill(0xcc);
    bytes[0x200..0x205].copy_from_slice(&[0xe9, 0x4b, 0x10, 0, 0]);
    bytes[0x450..0x45e].copy_from_slice(&[
        0xc7, 0x01, 0, 0x22, 0x40, 0, 0xc7, 0x46, 8, 0x0c, 0x22, 0x40, 0, 0xc3,
    ]);
    let recovered = run(&bytes, ResourceBounds::default()).unwrap();
    assert_eq!(recovered.functions.len(), 4);
    assert_eq!(recovered.virtual_tables.len(), 2);
    let first = &recovered.virtual_tables[0];
    assert_eq!(first.methods.len(), 3);
    assert_eq!(first.object_writes[0].instruction.get(), 0x0040_2050);
    assert_eq!(
        first.object_writes[0].origin,
        VirtualPointerWriteOrigin::ControlFlow
    );
    assert_eq!(
        first.boundary,
        VirtualTableBoundary::FollowingTable {
            slot: VirtualAddress::new(0x0040_220c),
        }
    );
    let second = &recovered.virtual_tables[1];
    assert_eq!(second.methods.len(), 1);
    assert_eq!(second.object_writes[0].instruction.get(), 0x0040_2056);
    assert_eq!(
        second.object_writes[0].origin,
        VirtualPointerWriteOrigin::ControlFlow
    );
    assert!(
        recovered
            .functions
            .iter()
            .all(|function| function.entry.get() < 0x0040_2000)
    );
}

#[test]
fn object_store_and_rtti_support_merge_at_one_table_address() {
    let mut bytes = msvc_rtti_image();
    bytes[0x250..0x257].copy_from_slice(&[0xc7, 0x01, 0x84, 0x21, 0x40, 0, 0xc3]);
    let recovered = run(&bytes, ResourceBounds::default()).unwrap();
    assert_eq!(recovered.virtual_tables.len(), 2);
    assert_eq!(
        recovered.virtual_tables[0]
            .rtti
            .unwrap()
            .type_descriptor
            .get(),
        0x0040_2080
    );
    assert_eq!(recovered.virtual_tables[0].object_writes.len(), 1);
    assert_eq!(stated_entries(&recovered).len(), 3);
}

#[test]
fn non_code_first_pointers_do_not_seed_functions_or_claim_tables() {
    let mut bytes = msvc_object_tables_image();
    bytes[0x600..0x614].fill(0);
    let recovered = run(&bytes, ResourceBounds::default()).unwrap();
    assert_eq!(stated_entries(&recovered).len(), 1);
    assert_eq!(recovered.virtual_tables.len(), 0);
}

#[test]
fn slots_that_point_inside_a_method_keep_their_table_and_state_no_entry() {
    let mut bytes = msvc_object_tables_image();
    // 0x401030: push esi; mov esi, ecx; pop esi; ret
    bytes[0x230..0x235].copy_from_slice(&[0x56, 0x8b, 0xf1, 0x5e, 0xc3]);
    bytes[0x608..0x60c].copy_from_slice(&0x0040_1031_u32.to_le_bytes());
    let recovered = run(&bytes, ResourceBounds::default()).unwrap();
    assert_eq!(recovered.virtual_tables[0].methods.len(), 3);
    assert!(
        recovered
            .functions
            .iter()
            .all(|function| function.entry.get() != 0x0040_1031)
    );
}

#[test]
fn recovered_code_whose_bytes_are_executable_addresses_is_no_table() {
    let mut bytes = msvc_object_tables_image();
    // 0x401000: mov [ecx], 0x401020; call 0x401020; ret
    bytes[0x200..0x20c]
        .copy_from_slice(&[0xc7, 0x01, 0x20, 0x10, 0x40, 0, 0xe8, 0x15, 0, 0, 0, 0xc3]);
    // 0x401020: xor [eax], dl; inc eax; add bl, al; ret, whose first four bytes are 0x00401030.
    bytes[0x220..0x226].copy_from_slice(&[0x30, 0x10, 0x40, 0, 0xc3, 0xc3]);
    let recovered = run(&bytes, ResourceBounds::default()).unwrap();
    assert!(
        recovered
            .virtual_tables
            .iter()
            .all(|table| table.address.get() != 0x0040_1020)
    );
    assert_eq!(recovered.virtual_tables.len(), 2);
}

#[test]
fn a_partial_last_pointer_is_a_mapping_boundary_without_zero_fill_targets() {
    let mut bytes = msvc_object_tables_image();
    bytes[0x252..0x256].copy_from_slice(&0x0040_23fc_u32.to_le_bytes());
    bytes[0x7fc..0x800].copy_from_slice(&0x0040_1020_u32.to_le_bytes());
    let recovered = run(&bytes, ResourceBounds::default()).unwrap();
    let table = recovered
        .virtual_tables
        .iter()
        .find(|table| table.address.get() == 0x0040_23fc)
        .unwrap();
    assert_eq!(table.methods.len(), 1);
    assert_eq!(
        table.boundary,
        VirtualTableBoundary::MappingEnd {
            slot: VirtualAddress::new(0x0040_2400)
        }
    );
}

#[test]
fn object_table_recovery_is_deterministic_and_obeys_resource_bounds() {
    let bytes = msvc_object_tables_image();
    let first = run(&bytes, ResourceBounds::default()).unwrap();
    let second = run(&bytes, ResourceBounds::default()).unwrap();
    assert_eq!(first.virtual_tables, second.virtual_tables);
    for bounds in [
        ResourceBounds::builder().entry_count(1).build(),
        ResourceBounds::builder().pass_memory_bytes(0).build(),
        ResourceBounds::builder().pass_time_budget_ms(0).build(),
    ] {
        assert!(run(&bytes, bounds).is_err());
    }
}
