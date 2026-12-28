use super::InitializerDiscovery;
use crate::recovery::discovery::declared_imports::named_slots;
use crate::recovery::discovery::metadata_coverage::MetadataCoverage;
use crate::recovery::seeds::Seeds;
use precision_binary_model::VirtualAddress;
use precision_fixtures::import_thunk_image;
use precision_loader::Loader;
use precision_loader_object::ObjectLoader;
use precision_pass_host::{PassBudget, PassContext, PassStop};
use precision_resource_bounds::ResourceBounds;
use std::collections::{BTreeMap, BTreeSet};

fn context(bounds: ResourceBounds) -> PassContext {
    precision_fixtures::checked_pass_context(&bounds, PassBudget::resource_declarations())
}

#[test]
fn initializer_import_slot_collection_uses_original_cardinality_and_memory() {
    let mut bytes = import_thunk_image();
    bytes[0x382..0x38e].copy_from_slice(b"_initterm_e\0");
    let image = ObjectLoader
        .load(&bytes, &ResourceBounds::default())
        .unwrap();
    let original = context(ResourceBounds::default());
    assert_eq!(
        named_slots(
            &image,
            &super::INITIALIZER_IMPORT_NAMES,
            &mut PassBudget::new(&original)
        )
        .unwrap(),
        BTreeSet::from([VirtualAddress::new(0x0040_1150)])
    );
    for (memory, bounds) in [
        (false, ResourceBounds::builder().entry_count(1).build()),
        (true, ResourceBounds::builder().pass_memory_bytes(1).build()),
    ] {
        let limited = context(bounds);
        let mut budget = PassBudget::new(&limited);
        if memory {
            budget.charge_payload(1).unwrap();
        } else {
            budget.charge::<u8>(0).unwrap();
        }
        assert!(matches!(
            named_slots(&image, &super::INITIALIZER_IMPORT_NAMES, &mut budget),
            Err(PassStop::Bound(_))
        ));
    }
}

#[test]
fn initializer_table_storage_and_traversal_keep_prior_budget_and_deadline() {
    let mut bytes = import_thunk_image();
    bytes[0x3a0..0x3a4].copy_from_slice(&0x0040_1020_u32.to_le_bytes());
    let image = ObjectLoader
        .load(&bytes, &ResourceBounds::default())
        .unwrap();
    let original = context(ResourceBounds::default());
    let metadata = MetadataCoverage::collect(&image, &mut PassBudget::new(&original)).unwrap();
    let instructions = BTreeMap::new();
    let seeds = Seeds::new();
    let slots = BTreeSet::new();
    let discovery = InitializerDiscovery::builder()
        .image(&image)
        .bytes(&bytes)
        .instructions(&instructions)
        .seeds(&seeds)
        .import_slots(&slots)
        .build();
    for (memory, bounds) in [
        (false, ResourceBounds::builder().entry_count(1).build()),
        (true, ResourceBounds::builder().pass_memory_bytes(1).build()),
    ] {
        let limited = context(bounds);
        let mut budget = PassBudget::new(&limited);
        if memory {
            budget.charge_payload(1).unwrap();
        } else {
            budget.charge::<u8>(0).unwrap();
        }
        assert!(matches!(
            discovery.table_entries(
                0x0040_11a0,
                0x0040_11a4,
                &metadata,
                &mut Seeds::new(),
                &mut budget
            ),
            Err(PassStop::Bound(_))
        ));
    }
    let expired = context(ResourceBounds::builder().pass_time_budget_ms(0).build());
    assert!(matches!(
        discovery.table_entries(
            0x0040_11a0,
            0x0040_11a4,
            &metadata,
            &mut Seeds::new(),
            &mut PassBudget::new(&expired)
        ),
        Err(PassStop::DeadlineReached)
    ));
}
