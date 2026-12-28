//! Requirement-based PE32 RTTI recovery and malformed-metadata isolation.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "synthetic metadata assertions"
)]

use precision_binary_model::VirtualAddress;
use precision_cpp::VirtualTableBoundary;
use precision_fixtures::msvc_rtti_image;
use precision_loader::Loader;
use precision_loader_object::ObjectLoader;
use precision_msvc_pelite::{MsvcMetadataError, MsvcMetadataRecovery, recover_rtti};
use precision_pass_host::{PassBudget, PassStop};
use precision_resource_bounds::ResourceBounds;

fn run(bytes: &[u8], bounds: ResourceBounds) -> Result<MsvcMetadataRecovery, PassStop> {
    let image = ObjectLoader
        .load(bytes, &ResourceBounds::default())
        .unwrap();
    let context = precision_fixtures::checked_pass_context(
        &bounds,
        precision_msvc::MsvcMetadata::resource_declarations(
            &precision_msvc_pelite::PeliteMsvcMetadata,
        ),
    );
    recover_rtti(&image, bytes, &mut PassBudget::new(&context))
}

#[test]
fn hierarchy_preserves_static_virtual_and_multiple_inheritance_evidence() {
    let recovered = run(&msvc_rtti_image(), ResourceBounds::default()).unwrap();
    assert_eq!(recovered.diagnostics.len(), 0);
    assert_eq!(recovered.classes.len(), 1);
    let class = &recovered.classes[0];
    assert_eq!(class.decorated_name.as_str(), ".?AVDerived@@");
    assert_eq!(class.attributes, 3);
    assert_eq!(class.bases.len(), 3);
    assert_eq!(class.bases[0].contained_bases, 2);
    assert_eq!(class.bases[1].decorated_name.as_str(), ".?AVBaseA@@");
    assert_eq!(class.bases[1].displacement.vbtable_pointer_offset, -1);
    let virtual_base = &class.bases[2];
    assert_eq!(virtual_base.decorated_name.as_str(), ".?AVBaseV@@");
    assert_eq!(virtual_base.displacement.member_offset, 4);
    assert_eq!(virtual_base.displacement.vbtable_pointer_offset, 8);
    assert_eq!(virtual_base.displacement.vbtable_entry_offset, 4);
    assert_eq!(virtual_base.class_hierarchy, None);
}

#[test]
fn distinct_slots_and_secondary_virtual_pointers_retain_their_encoded_evidence() {
    let recovered = run(&msvc_rtti_image(), ResourceBounds::default()).unwrap();
    assert_eq!(recovered.virtual_tables.len(), 2);
    let first = &recovered.virtual_tables[0];
    assert_eq!(first.address.get(), 0x0040_2184);
    assert_eq!(first.rtti.unwrap().object_offset, 0);
    assert_eq!(first.methods.len(), 3);
    assert_eq!(first.methods[0].target, first.methods[2].target);
    assert_eq!(first.methods[0].index.get(), 0);
    assert_eq!(first.methods[2].index.get(), 2);
    assert_eq!(
        first.boundary,
        VirtualTableBoundary::FollowingLocator {
            slot: VirtualAddress::new(0x0040_2190)
        }
    );
    let secondary = &recovered.virtual_tables[1];
    assert_eq!(secondary.rtti.unwrap().object_offset, 8);
    assert_eq!(secondary.methods.len(), 1);
    assert_eq!(
        secondary.boundary,
        VirtualTableBoundary::NonCodePointer {
            slot: VirtualAddress::new(0x0040_2198),
            target: VirtualAddress::new(0)
        }
    );
}

#[test]
fn unsupported_locator_is_diagnosed_without_discarding_the_other_table() {
    let mut bytes = msvc_rtti_image();
    bytes[0x400..0x404].copy_from_slice(&1_u32.to_le_bytes());
    let recovered = run(&bytes, ResourceBounds::default()).unwrap();
    assert_eq!(recovered.classes.len(), 1);
    assert_eq!(recovered.virtual_tables.len(), 1);
    assert_eq!(recovered.virtual_tables[0].rtti.unwrap().object_offset, 8);
    assert!(recovered.diagnostics.iter().any(|diagnostic| matches!(
        diagnostic.cause,
        MsvcMetadataError::LocatorSignature { signature: 1 }
    )));
}

#[test]
fn exception_metadata_aliases_do_not_become_locator_diagnostics() {
    let mut bytes = msvc_rtti_image();
    for (offset, words) in [
        (
            0x600,
            vec![0x0040_2204_u32, 0x0040_220c, 0x0040_1020, 0, 0x0040_2080, 1],
        ),
        (
            0x640,
            vec![0x0040_2244_u32, 1, 0x0040_224c, 0, 0x0040_20a0, 0],
        ),
    ] {
        for (index, word) in words.into_iter().enumerate() {
            let start = offset + index * 4;
            bytes[start..start + 4].copy_from_slice(&word.to_le_bytes());
        }
    }
    let recovered = run(&bytes, ResourceBounds::default()).unwrap();
    assert!(recovered.diagnostics.is_empty());
    assert_eq!(recovered.classes.len(), 1);
    assert_eq!(recovered.virtual_tables.len(), 2);
}

#[test]
fn legacy_base_descriptor_can_end_exactly_at_the_file_backing_boundary() {
    let mut bytes = msvc_rtti_image();
    let descriptor = bytes[0x500..0x518].to_vec();
    bytes[0x7e8..0x800].copy_from_slice(&descriptor);
    bytes[0x460..0x464].copy_from_slice(&0x0040_23e8_u32.to_le_bytes());
    let recovered = run(&bytes, ResourceBounds::default()).unwrap();
    assert_eq!(recovered.classes.len(), 1);
    assert_eq!(recovered.classes[0].bases[0].descriptor.get(), 0x0040_23e8);
    assert_eq!(recovered.classes[0].bases[0].class_hierarchy, None);
}

#[test]
fn extended_base_descriptor_requires_and_retains_its_hierarchy_pointer() {
    let mut bytes = msvc_rtti_image();
    bytes[0x514..0x518].copy_from_slice(&0x40_u32.to_le_bytes());
    bytes[0x518..0x51c].copy_from_slice(&0x0040_2040_u32.to_le_bytes());
    let recovered = run(&bytes, ResourceBounds::default()).unwrap();
    assert_eq!(
        recovered.classes[0].bases[0].class_hierarchy,
        Some(VirtualAddress::new(0x0040_2040))
    );
    bytes[0x518..0x51c].fill(0);
    let recovered = run(&bytes, ResourceBounds::default()).unwrap();
    assert_eq!(recovered.classes.len(), 0);
    assert!(recovered.diagnostics.iter().any(|diagnostic| matches!(
        diagnostic.cause,
        MsvcMetadataError::MissingBaseHierarchy { .. }
    )));
}

#[test]
fn inconsistent_hierarchy_ranges_and_roots_are_refused() {
    for (offset, value) in [(0x504, 1_u32), (0x524, 2), (0x500, 0x0040_20a0)] {
        let mut bytes = msvc_rtti_image();
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        let recovered = run(&bytes, ResourceBounds::default()).unwrap();
        assert_eq!(recovered.classes.len(), 0);
        assert!(recovered.diagnostics.iter().any(|diagnostic| matches!(
            diagnostic.cause,
            MsvcMetadataError::HierarchyRange { .. } | MsvcMetadataError::RootMismatch { .. }
        )));
    }
}

#[test]
fn unterminated_names_and_truncated_base_arrays_are_explicit_refusals() {
    let mut bytes = msvc_rtti_image();
    bytes[0x40c..0x410].copy_from_slice(&0x0040_23f0_u32.to_le_bytes());
    bytes[0x42c..0x430].copy_from_slice(&0x0040_23f0_u32.to_le_bytes());
    bytes[0x500..0x504].copy_from_slice(&0x0040_23f0_u32.to_le_bytes());
    bytes[0x7f8..0x800].copy_from_slice(b".?AVAAAA");
    let recovered = run(&bytes, ResourceBounds::default()).unwrap();
    assert_eq!(recovered.classes.len(), 0);
    assert!(
        recovered.diagnostics.iter().any(|diagnostic| matches!(
            diagnostic.cause,
            MsvcMetadataError::UnterminatedName { .. }
        ))
    );
    let mut bytes = msvc_rtti_image();
    bytes[0x44c..0x450].copy_from_slice(&0x0040_23fc_u32.to_le_bytes());
    let recovered = run(&bytes, ResourceBounds::default()).unwrap();
    assert_eq!(recovered.classes.len(), 0);
    assert!(
        recovered
            .diagnostics
            .iter()
            .any(|diagnostic| matches!(diagnostic.cause, MsvcMetadataError::Unmapped { .. }))
    );
}

#[test]
fn method_run_ending_at_the_mapping_boundary_remains_partial() {
    let mut bytes = msvc_rtti_image();
    bytes[0x7f8..0x7fc].copy_from_slice(&0x0040_2000_u32.to_le_bytes());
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
fn metadata_traversal_is_deterministic_and_resource_bounded() {
    let bytes = msvc_rtti_image();
    let first = run(&bytes, ResourceBounds::default()).unwrap();
    let second = run(&bytes, ResourceBounds::default()).unwrap();
    assert_eq!(first.classes, second.classes);
    assert_eq!(first.virtual_tables, second.virtual_tables);
    for bounds in [
        ResourceBounds::builder().entry_count(1).build(),
        ResourceBounds::builder().pass_memory_bytes(0).build(),
        ResourceBounds::builder().pass_time_budget_ms(0).build(),
    ] {
        assert!(run(&bytes, bounds).is_err());
    }
}

#[test]
fn an_oversized_declared_structure_is_refused_per_locator_and_the_pass_continues() {
    let bytes = msvc_rtti_image();
    let recovered = run(
        &bytes,
        ResourceBounds::builder()
            .declared_structure_size_bytes(1)
            .build(),
    )
    .unwrap();
    assert!(!recovered.diagnostics.is_empty());
    assert!(recovered.diagnostics.iter().all(|diagnostic| matches!(
        diagnostic.cause,
        MsvcMetadataError::DeclaredStructureSize { limit_bytes: 1, .. }
    )));
}

#[test]
fn a_class_whose_tables_hold_no_method_is_still_listed() {
    let mut bytes = msvc_rtti_image();
    // The first method slot of both tables no longer points to code.
    bytes[0x584..0x588].fill(0);
    bytes[0x594..0x598].fill(0);
    let recovered = run(&bytes, ResourceBounds::default()).unwrap();
    assert_eq!(recovered.diagnostics.len(), 0);
    assert_eq!(recovered.virtual_tables.len(), 0);
    let [class] = recovered.classes.as_slice() else {
        panic!("the declared class required")
    };
    assert_eq!(class.decorated_name.as_str(), ".?AVDerived@@");
}

#[test]
fn an_oversized_base_array_beside_a_valid_one_refuses_its_locator_alone() {
    let mut bytes = msvc_rtti_image();
    // The second locator names a hierarchy of its own, which declares a base array above the limit.
    bytes[0x430..0x434].copy_from_slice(&0x0040_2200_u32.to_le_bytes());
    for (index, word) in [0_u32, 0, 0x0100_0000, 0x0040_2060].into_iter().enumerate() {
        let start = 0x600 + index * 4;
        bytes[start..start + 4].copy_from_slice(&word.to_le_bytes());
    }
    let recovered = run(
        &bytes,
        ResourceBounds::builder()
            .declared_structure_size_bytes(256)
            .build(),
    )
    .unwrap();
    assert_eq!(recovered.classes.len(), 1);
    assert_eq!(recovered.virtual_tables.len(), 1);
    assert_eq!(recovered.virtual_tables[0].rtti.unwrap().object_offset, 0);
    let [diagnostic] = recovered.diagnostics.as_slice() else {
        panic!("one refusal of the oversized hierarchy required")
    };
    assert_eq!(diagnostic.address.get(), 0x0040_2020);
    assert!(matches!(
        diagnostic.cause,
        MsvcMetadataError::DeclaredStructureSize {
            limit_bytes: 256,
            ..
        }
    ));
}

#[test]
fn shared_cpp_evidence_round_trips_without_losing_virtual_displacements_or_slots() {
    let recovered = run(&msvc_rtti_image(), ResourceBounds::default()).unwrap();
    let classes = serde_json::to_string(&recovered.classes).unwrap();
    let tables = serde_json::to_string(&recovered.virtual_tables).unwrap();
    assert_eq!(
        serde_json::from_str::<Vec<precision_cpp::RttiClass>>(&classes).unwrap(),
        recovered.classes
    );
    assert_eq!(
        serde_json::from_str::<Vec<precision_cpp::VirtualTable>>(&tables).unwrap(),
        recovered.virtual_tables
    );
}

proptest::proptest! {
    #[test]
    fn arbitrary_metadata_bytes_never_escape_the_bounded_reader(
        mutations in proptest::collection::vec((0_usize..0x400, proptest::prelude::any::<u8>()), 0..64)
    ) {
        let mut bytes = msvc_rtti_image();
        for (offset, value) in mutations { bytes[0x400 + offset] = value; }
        let bounds = ResourceBounds::builder().entry_count(1024).build();
        if let Ok(recovered) = run(&bytes, bounds) {
            for table in recovered.virtual_tables {
                proptest::prop_assert!(!table.methods.is_empty());
                for method in table.methods {
                    proptest::prop_assert!((0x0040_1000..0x0040_1200).contains(&method.target.get()));
                }
            }
        }
    }
}
