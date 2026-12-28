//! Imports, exports, relocations and the TLS directory, read from images whose tables the tests lay out.

use precision_loader::{ExportTarget, ImportKind, Loader, Relocation, RelocationKind};
use precision_loader_object::ObjectLoader;
use precision_resource_bounds::ResourceBounds;

use crate::support::{CALLBACK_ONE, CALLBACK_TWO, SampleOptions, address, sample_image};

fn load() -> precision_loader::LoadedImage {
    ObjectLoader
        .load(
            &sample_image(SampleOptions::default()),
            &ResourceBounds::default(),
        )
        .unwrap()
}

#[test]
fn raw_sections_with_no_virtual_length_back_all_five_directories() {
    let bytes = sample_image(SampleOptions {
        implicit_directory_lengths: true,
        ..SampleOptions::default()
    });
    let image = ObjectLoader
        .load(&bytes, &ResourceBounds::default())
        .unwrap();

    assert_eq!(
        image.identity(),
        precision_binary_model::InputIdentity::of_content(&bytes)
    );
    assert_eq!(image.imports()[1].name(), "user32.dll");
    assert_eq!(image.exports().unwrap().symbols()[0].name(), Some("Alpha"));
    assert_eq!(image.relocations()[3].address(), address(0x2010));
    assert_eq!(image.tls().unwrap().callbacks()[1], address(0x1200));
    let handlers = image
        .load_configuration()
        .unwrap()
        .safe_seh_table()
        .unwrap();
    assert_eq!(handlers.address(), address(0x2600));
    assert_eq!(handlers.handlers().len(), 2);

    let explicit = load();
    assert_eq!(image.mapping(), explicit.mapping());
    assert_eq!(image.imports(), explicit.imports());
    assert_eq!(image.exports(), explicit.exports());
    assert_eq!(image.relocations(), explicit.relocations());
    assert_eq!(image.tls(), explicit.tls());
    assert_eq!(image.load_configuration(), explicit.load_configuration());
}

#[test]
fn the_imports_are_listed_by_module_with_their_names_hints_ordinals_and_slots() {
    let image = load();

    let [kernel, user] = image.imports() else {
        panic!("two modules expected");
    };
    assert_eq!(kernel.name(), "kernel32.dll");
    let [by_name, by_ordinal] = kernel.symbols() else {
        panic!("two symbols expected");
    };
    assert_eq!(
        by_name.kind(),
        &ImportKind::ByName {
            hint: 0x123,
            name: "ExitProcess".to_owned()
        }
    );
    assert_eq!(by_name.slot(), address(0x20a0));
    assert_eq!(by_ordinal.kind(), &ImportKind::ByOrdinal(5));
    assert_eq!(by_ordinal.slot(), address(0x20a4));
    assert_eq!(user.name(), "user32.dll");
    let kernel_descriptor = kernel.descriptor_range().unwrap();
    let user_descriptor = user.descriptor_range().unwrap();
    assert_eq!(
        kernel_descriptor.start(),
        address(crate::support::IMPORT_OFFSET + crate::support::TABLES_RVA)
    );
    assert_eq!(kernel_descriptor.length(), 20);
    assert_eq!(
        user_descriptor.start().get(),
        kernel_descriptor.start().get() + 20
    );
    assert_eq!(user_descriptor.length(), 20);
    let [message_box] = user.symbols() else {
        panic!("one symbol expected");
    };
    assert_eq!(
        message_box.kind(),
        &ImportKind::ByName {
            hint: 7,
            name: "MessageBoxA".to_owned()
        }
    );
    assert_eq!(message_box.slot(), address(0x2120));
}

#[test]
fn the_exports_carry_ordinals_names_addresses_and_forwarders() {
    let image = load();

    let table = image.exports().expect("the image exports");
    assert_eq!(table.module_name(), "test.dll");
    assert_eq!(table.ordinal_base(), 1);
    let listed: Vec<(u32, Option<&str>, &ExportTarget)> = table
        .symbols()
        .iter()
        .map(|symbol| (symbol.ordinal(), symbol.name(), symbol.target()))
        .collect();
    assert_eq!(
        listed,
        [
            (1, Some("Alpha"), &ExportTarget::Address(address(0x1010))),
            (2, None, &ExportTarget::Address(address(0x1020))),
            (
                3,
                Some("Beta"),
                &ExportTarget::Forwarder("other.Target".to_owned())
            ),
        ]
    );
}

#[test]
fn the_relocations_leave_out_the_padding_of_their_blocks() {
    let image = load();

    assert_eq!(
        image.relocations(),
        [
            Relocation::builder()
                .address(address(0x1010))
                .kind(RelocationKind::HighLow)
                .build(),
            Relocation::builder()
                .address(address(0x1020))
                .kind(RelocationKind::HighLow)
                .build(),
            Relocation::builder()
                .address(address(0x2004))
                .kind(RelocationKind::HighLow)
                .build(),
            Relocation::builder()
                .address(address(0x2010))
                .kind(RelocationKind::Low)
                .build(),
        ]
    );
}

#[test]
fn the_tls_directory_lists_its_fields_and_its_callbacks_in_order() {
    let image = load();

    let tls = image.tls().expect("the image has a TLS directory");
    assert_eq!(tls.raw_data_start(), address(0x3000));
    assert_eq!(tls.raw_data_end(), address(0x3010));
    assert_eq!(tls.index_address(), address(0x3010));
    assert_eq!(tls.zero_fill_size(), 0x20);
    assert_eq!(tls.characteristics(), 0);
    assert_eq!(
        tls.callbacks(),
        [
            precision_binary_model::VirtualAddress::new(u64::from(CALLBACK_ONE)),
            precision_binary_model::VirtualAddress::new(u64::from(CALLBACK_TWO)),
        ]
    );
}

#[test]
fn an_image_without_the_directories_has_none_of_them() {
    let bytes = crate::support::ImageBuilder::new()
        .section(crate::support::SectionSpec {
            name: ".text",
            rva: 0x1000,
            virtual_size: 0x10,
            characteristics: crate::support::CODE,
            data: vec![0x90; 0x10],
        })
        .build();

    let image = ObjectLoader
        .load(&bytes, &ResourceBounds::default())
        .unwrap();

    assert_eq!(image.imports(), []);
    assert!(image.exports().is_none());
    assert_eq!(image.relocations(), []);
    assert!(image.tls().is_none());
    assert!(image.load_configuration().is_none());
    assert!(image.entry_point().is_none());
}
