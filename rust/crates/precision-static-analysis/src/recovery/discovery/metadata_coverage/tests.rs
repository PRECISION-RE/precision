use super::MetadataCoverage;
use precision_binary_model::{AddressRange, VirtualAddress};
use precision_fixtures::import_thunk_image;
use precision_loader::{ImportKind, ImportedModule, ImportedSymbol, LoadedImage, Loader};
use precision_loader_object::ObjectLoader;
use precision_pass_host::{PassBudget, PassContext, PassStop};
use precision_resource_bounds::ResourceBounds;

fn context(bounds: ResourceBounds) -> PassContext {
    precision_fixtures::checked_pass_context(&bounds, PassBudget::resource_declarations())
}

#[test]
fn parsed_descriptors_and_adjacent_iat_slots_have_exact_half_open_boundaries() {
    let image = ObjectLoader
        .load(&import_thunk_image(), &ResourceBounds::default())
        .unwrap();
    let context = context(ResourceBounds::default());
    let coverage = MetadataCoverage::collect(&image, &mut PassBudget::new(&context)).unwrap();
    for address in [
        0x0040_1100,
        0x0040_1110,
        0x0040_1113,
        0x0040_1150,
        0x0040_1157,
    ] {
        assert!(coverage.contains(VirtualAddress::new(address)));
    }
    for address in [0x0040_10ff, 0x0040_1114, 0x0040_114f, 0x0040_1158] {
        assert!(!coverage.contains(VirtualAddress::new(address)));
    }
    for (address, length, expected) in [
        (0x0040_10ff, 1, false),
        (0x0040_10ff, 2, true),
        (0x0040_1113, 2, true),
        (0x0040_1114, 1, false),
    ] {
        assert_eq!(
            coverage.overlaps(
                VirtualAddress::new(address),
                std::num::NonZeroU8::new(length).unwrap()
            ),
            expected
        );
    }
}

#[test]
fn overlapping_metadata_is_unified_without_masking_gaps_or_full_width_boundaries() {
    let original = ObjectLoader
        .load(&import_thunk_image(), &ResourceBounds::default())
        .unwrap();
    let module = |start, length, slot| {
        ImportedModule::builder()
            .name("fixture.dll".to_owned())
            .descriptor_range(
                AddressRange::builder()
                    .start(VirtualAddress::new(start))
                    .length(length)
                    .build()
                    .unwrap(),
            )
            .symbols(vec![
                ImportedSymbol::builder()
                    .kind(ImportKind::ByOrdinal(1))
                    .slot(VirtualAddress::new(slot))
                    .build(),
            ])
            .build()
    };
    let image = LoadedImage::builder()
        .identity(original.identity())
        .machine(original.machine())
        .image_base(original.image_base())
        .maybe_entry_point(original.entry_point())
        .sections(original.sections().to_vec())
        .mapping(original.mapping().clone())
        .imports(vec![
            module(12, 20, 32),
            module(0, 20, 8),
            module(u64::MAX - 4, 4, u64::MAX),
        ])
        .relocations(Vec::new())
        .build();
    let context = context(ResourceBounds::default());
    let coverage = MetadataCoverage::collect(&image, &mut PassBudget::new(&context)).unwrap();
    for address in [0, 8, 19, 20, 31, 32, 35, u64::MAX - 4, u64::MAX - 1] {
        assert!(coverage.contains(VirtualAddress::new(address)));
    }
    for address in [36, 100, u64::MAX - 5, u64::MAX] {
        assert!(!coverage.contains(VirtualAddress::new(address)));
    }
}

#[test]
fn import_metadata_observes_prior_storage_and_deadline_without_reset() {
    let image = ObjectLoader
        .load(&import_thunk_image(), &ResourceBounds::default())
        .unwrap();
    for memory in [false, true] {
        let bounds = if memory {
            ResourceBounds::builder().pass_memory_bytes(16).build()
        } else {
            ResourceBounds::builder().entry_count(1).build()
        };
        let context = context(bounds);
        let mut budget = PassBudget::new(&context);
        if memory {
            budget.charge_payload(16).unwrap();
        } else {
            budget.charge::<u8>(0).unwrap();
        }
        assert!(matches!(
            MetadataCoverage::collect(&image, &mut budget),
            Err(PassStop::Bound(_))
        ));
    }
    let expired = context(ResourceBounds::builder().pass_time_budget_ms(0).build());
    assert!(matches!(
        MetadataCoverage::collect(&image, &mut PassBudget::new(&expired)),
        Err(PassStop::DeadlineReached)
    ));
}
