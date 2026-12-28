//! The load configuration and its table of safe exception handlers, bounded by the size the directory declares.

use precision_binary_model::RelativeVirtualAddress;
use precision_loader::{ImagePart, LoadConfigurationField, LoadError, Loader};
use precision_loader_object::ObjectLoader;
use precision_resource_bounds::{ResourceBound, ResourceBounds};

use crate::support::{IMAGE_BASE, SampleOptions, address, sample_image};

fn load_with(
    options: SampleOptions,
    bounds: &ResourceBounds,
) -> Result<precision_loader::LoadedImage, LoadError> {
    ObjectLoader.load(&sample_image(options), bounds)
}

#[test]
fn a_directory_that_reaches_the_handler_count_gives_its_fields_and_its_table() {
    let image = load_with(SampleOptions::default(), &ResourceBounds::default()).unwrap();

    let configuration = image.load_configuration().expect("a load configuration");
    assert_eq!(configuration.declared_size(), 0x48);
    assert_eq!(
        configuration.get(LoadConfigurationField::TimeDateStamp),
        Some(0x43e8_b9d4)
    );
    assert_eq!(
        configuration.get(LoadConfigurationField::MajorVersion),
        Some(1)
    );
    assert_eq!(
        configuration.get(LoadConfigurationField::MinorVersion),
        Some(2)
    );
    assert_eq!(
        configuration.get(LoadConfigurationField::SecurityCookie),
        Some(IMAGE_BASE + 0x3004)
    );
    assert_eq!(
        configuration.get(LoadConfigurationField::SeHandlerCount),
        Some(2)
    );
    let table = configuration.safe_seh_table().expect("a handler table");
    assert_eq!(table.address(), address(0x2600));
    assert_eq!(
        table.handlers(),
        [
            RelativeVirtualAddress::new(0x1300),
            RelativeVirtualAddress::new(0x1340)
        ]
    );
}

#[test]
fn a_field_beyond_the_declared_size_is_absent_and_never_zero() {
    let image = load_with(SampleOptions::default(), &ResourceBounds::default()).unwrap();

    let configuration = image.load_configuration().unwrap();
    assert_eq!(
        configuration.get(LoadConfigurationField::GuardCfCheckFunctionPointer),
        None
    );
    assert_eq!(configuration.get(LoadConfigurationField::GuardFlags), None);
    assert!(
        configuration
            .values()
            .iter()
            .all(|value| value.field().offset() + value.field().width() <= 0x48)
    );
}

#[test]
fn a_directory_that_stops_before_the_handler_table_declares_none() {
    let options = SampleOptions {
        load_configuration_size: 0x40,
        ..SampleOptions::default()
    };

    let image = load_with(options, &ResourceBounds::default()).unwrap();

    let configuration = image.load_configuration().unwrap();
    assert_eq!(configuration.declared_size(), 0x40);
    assert_eq!(
        configuration.get(LoadConfigurationField::SecurityCookie),
        Some(IMAGE_BASE + 0x3004)
    );
    assert_eq!(
        configuration.get(LoadConfigurationField::SeHandlerTable),
        None
    );
    assert_eq!(
        configuration.get(LoadConfigurationField::SeHandlerCount),
        None
    );
    assert!(configuration.safe_seh_table().is_none());
}

#[test]
fn a_directory_of_sixteen_bytes_gives_only_the_fields_it_holds() {
    let options = SampleOptions {
        load_configuration_size: 0x10,
        ..SampleOptions::default()
    };

    let image = load_with(options, &ResourceBounds::default()).unwrap();

    let fields: Vec<LoadConfigurationField> = image
        .load_configuration()
        .unwrap()
        .values()
        .iter()
        .map(|value| value.field())
        .collect();
    assert_eq!(
        fields,
        [
            LoadConfigurationField::TimeDateStamp,
            LoadConfigurationField::MajorVersion,
            LoadConfigurationField::MinorVersion,
            LoadConfigurationField::GlobalFlagsClear,
        ]
    );
}

#[test]
fn a_directory_too_small_to_hold_a_field_gives_none() {
    let options = SampleOptions {
        load_configuration_size: 2,
        ..SampleOptions::default()
    };

    let image = load_with(options, &ResourceBounds::default()).unwrap();

    assert_eq!(image.load_configuration().unwrap().values(), []);
}

#[test]
fn a_size_above_the_declared_structure_bound_is_refused_before_anything_is_read() {
    let bounds = ResourceBounds::builder()
        .declared_structure_size_bytes(0x40)
        .build();

    let error = load_with(SampleOptions::default(), &bounds).unwrap_err();

    assert!(matches!(
        error,
        LoadError::Bound(bound) if matches!(
            bound,
            precision_resource_bounds::ResourceBoundError::LimitReached {
                bound: ResourceBound::DeclaredStructureSize,
                attempted: 0x48,
                ..
            }
        )
    ));
}

#[test]
fn a_size_that_reaches_beyond_the_data_of_its_section_is_a_truncation() {
    let options = SampleOptions {
        load_configuration_size: 0x10_000,
        ..SampleOptions::default()
    };

    let error = load_with(options, &ResourceBounds::default()).unwrap_err();

    assert!(matches!(
        error,
        LoadError::Truncated {
            part: ImagePart::LoadConfiguration,
            length: 0x10_000,
            ..
        }
    ));
}

#[test]
fn a_handler_count_above_the_entry_bound_is_refused() {
    let bounds = ResourceBounds::builder().entry_count(1).build();

    let error = load_with(SampleOptions::default(), &bounds).unwrap_err();

    assert!(matches!(
        error,
        LoadError::Bound(
            precision_resource_bounds::ResourceBoundError::LimitReached {
                bound: ResourceBound::EntryCount,
                ..
            }
        )
    ));
}

#[test]
fn a_handler_table_that_reaches_beyond_its_section_is_a_truncation() {
    let options = SampleOptions {
        safe_handler_count: 0x1000,
        ..SampleOptions::default()
    };

    let error = load_with(options, &ResourceBounds::default()).unwrap_err();

    assert!(matches!(
        error,
        LoadError::Truncated {
            part: ImagePart::SafeSehTable,
            ..
        }
    ));
}

#[test]
fn a_directory_that_declares_no_handler_has_no_table() {
    let options = SampleOptions {
        safe_handler_count: 0,
        ..SampleOptions::default()
    };

    let image = load_with(options, &ResourceBounds::default()).unwrap();

    assert!(
        image
            .load_configuration()
            .unwrap()
            .safe_seh_table()
            .is_none()
    );
}
