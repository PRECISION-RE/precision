//! Hosted loading, retained input identity and recovery of the original input file.

use precision_binary_model::InputIdentity;
use precision_loader::Machine;
use precision_operations::OperationError;
use precision_resource_bounds::ResourceBounds;

use crate::support::{Workspace, human};

mod input_reading;

#[test]
fn section_name_refusal_cannot_publish_and_a_later_admitted_image_loads() {
    use precision_pass_host::{PassFailure, PassFailureKind, PassStop};
    use precision_resource_bounds::{ResourceBound, ResourceBoundError};
    use std::error::Error;

    let workspace = Workspace::new();
    let (refused, _) = workspace.write_image("section-name.exe");
    let mut bytes = std::fs::read(&refused).unwrap();
    bytes[0x178..0x180].copy_from_slice(b"\xff\xff\0xxxxx");
    std::fs::write(&refused, bytes).unwrap();
    let operations = workspace.operations_with(
        precision_operations::OperationsConfig::builder()
            .bounds(
                ResourceBounds::builder()
                    .declared_structure_size_bytes(5)
                    .build(),
            )
            .build(),
    );
    let error = operations
        .load_input(&refused, &human("cli", "alice"))
        .unwrap_err();
    let pass = error
        .source()
        .unwrap()
        .downcast_ref::<PassFailure>()
        .unwrap();
    assert!(matches!(
        pass.kind(),
        PassFailureKind::Stopped(PassStop::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::DeclaredStructureSize,
            limit: 5,
            attempted: 6,
        }))
    ));
    let status = operations.status().unwrap();
    assert_eq!(status.inputs(), [] as [InputIdentity; 0]);
    assert!(status.journal_sequence().is_none());
    let (healthy, identity) = workspace.write_image("healthy-section.exe");
    assert_eq!(
        operations
            .load_input(&healthy, &human("cli", "alice"))
            .unwrap()
            .continue_value()
            .expect("input loading completed")
            .image()
            .identity(),
        identity
    );
}

#[test]
fn loading_a_file_gives_its_image_under_the_identity_of_its_content() {
    let workspace = Workspace::new();
    let operations = workspace.operations();
    let (path, identity) = workspace.write_image("small.exe");

    let loaded = operations
        .load_input(&path, &human("cli", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading completed");

    assert_eq!(loaded.image().identity(), identity);
    assert_eq!(loaded.image().machine(), Machine::I386);
    assert_eq!(loaded.image().sections().len(), 1);
    assert_eq!(loaded.bytes().len(), 0x400);
}

#[test]
fn loading_makes_the_project_analyse_the_input_once() {
    let workspace = Workspace::new();
    let operations = workspace.operations();
    let (path, identity) = workspace.write_image("small.exe");

    operations
        .load_input(&path, &human("cli", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading completed");
    operations
        .load_input(&path, &human("cli", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading completed");

    let status = operations.status().unwrap();
    assert_eq!(status.inputs(), [identity]);
    assert_eq!(
        status
            .journal_sequence()
            .map(precision_journal::Sequence::get),
        Some(1)
    );
}

#[test]
fn a_later_run_finds_the_input_again_through_the_location_the_project_remembers() {
    let workspace = Workspace::new();
    let (path, identity) = workspace.write_image("small.exe");
    {
        let operations = workspace.operations();
        operations
            .load_input(&path, &human("cli", "alice"))
            .unwrap()
            .continue_value()
            .expect("input loading completed");
    }

    let operations = workspace.operations();
    let image = operations
        .image(identity)
        .unwrap()
        .continue_value()
        .expect("image loading completed");

    assert_eq!(image.image().identity(), identity);
}

#[test]
fn an_identity_the_project_never_loaded_is_not_loaded() {
    let workspace = Workspace::new();
    let operations = workspace.operations();
    let unknown = InputIdentity::of_content(b"never loaded");

    let error = operations.image(unknown).unwrap_err();

    assert!(
        matches!(error, OperationError::InputNotLoaded { input } if input == unknown),
        "{error:?}"
    );
}

#[test]
fn a_file_that_changed_since_it_was_loaded_is_refused_with_both_identities() {
    let workspace = Workspace::new();
    let (path, identity) = workspace.write_image("small.exe");
    {
        let operations = workspace.operations();
        operations
            .load_input(&path, &human("cli", "alice"))
            .unwrap()
            .continue_value()
            .expect("input loading completed");
    }
    std::fs::write(&path, b"another content").unwrap();

    let operations = workspace.operations();
    let error = operations.image(identity).unwrap_err();

    assert!(
        matches!(
            error,
            OperationError::InputFileChanged { expected, found, .. }
                if expected == identity && found == InputIdentity::of_content(b"another content")
        ),
        "{error:?}"
    );
}

#[test]
fn a_file_the_loader_refuses_is_a_typed_pass_failure_and_the_project_stays_usable() {
    let workspace = Workspace::new();
    let operations = workspace.operations();
    let refused = workspace.root().join("garbage.bin");
    std::fs::write(&refused, b"this is not an executable").unwrap();

    let error = operations
        .load_input(&refused, &human("cli", "alice"))
        .unwrap_err();

    assert!(matches!(error, OperationError::Pass(_)), "{error:?}");
    let (path, _) = workspace.write_image("small.exe");
    assert!(matches!(
        operations.load_input(&path, &human("cli", "alice")),
        Ok(std::ops::ControlFlow::Continue(_))
    ));
}

#[test]
fn a_missing_file_is_reported_with_its_path() {
    let workspace = Workspace::new();
    let operations = workspace.operations();
    let missing = workspace.root().join("missing.exe");

    let error = operations
        .load_input(&missing, &human("cli", "alice"))
        .unwrap_err();

    assert!(
        matches!(&error, OperationError::InputUnreadable { path, .. } if path == &missing),
        "{error:?}"
    );
}

#[test]
fn a_file_above_the_bound_on_the_size_of_an_input_is_refused_before_it_is_read() {
    use precision_resource_bounds::{ResourceBound, ResourceBoundError};
    use std::error::Error;

    let workspace = Workspace::new();
    let operations = workspace.operations_with(
        precision_operations::OperationsConfig::builder()
            .bounds(ResourceBounds::builder().input_size_bytes(16).build())
            .build(),
    );
    let (path, _) = workspace.write_image("small.exe");

    let error = operations
        .load_input(&path, &human("cli", "alice"))
        .unwrap_err();

    let expected = ResourceBoundError::LimitReached {
        bound: ResourceBound::InputSize,
        limit: 16,
        attempted: std::fs::metadata(&path).unwrap().len(),
    };
    assert!(
        matches!(&error, OperationError::Bound(found) if found == &expected),
        "{error:?}"
    );
    assert_eq!(
        error.source().unwrap().downcast_ref::<ResourceBoundError>(),
        Some(&expected)
    );
    assert_eq!(error.to_string(), expected.to_string());
    assert!(error.source().unwrap().source().is_none());
    assert_eq!(
        operations.status().unwrap().inputs(),
        [] as [InputIdentity; 0]
    );
    assert!(operations.status().unwrap().journal_sequence().is_none());
}

#[test]
fn a_refused_input_size_preserves_empty_history_and_later_healthy_loading() {
    use precision_resource_bounds::{ResourceBound, ResourceBoundError};
    use std::error::Error;

    let workspace = Workspace::new();
    let (healthy, identity) = workspace.write_image("healthy.exe");
    let mut bytes = std::fs::read(&healthy).unwrap();
    let limit = bytes.len() as u64;
    bytes.push(0);
    let refused = workspace.root().join("oversized.exe");
    std::fs::write(&refused, bytes).unwrap();
    let operations = workspace.operations_with(
        precision_operations::OperationsConfig::builder()
            .bounds(ResourceBounds::builder().input_size_bytes(limit).build())
            .build(),
    );
    let error = operations
        .load_input(&refused, &human("cli", "alice"))
        .unwrap_err();
    assert_eq!(
        error.source().unwrap().downcast_ref::<ResourceBoundError>(),
        Some(&ResourceBoundError::LimitReached {
            bound: ResourceBound::InputSize,
            limit,
            attempted: limit + 1,
        })
    );
    assert_eq!(
        operations.status().unwrap().inputs(),
        [] as [InputIdentity; 0]
    );
    assert!(operations.status().unwrap().journal_sequence().is_none());
    assert_eq!(
        operations
            .load_input(&healthy, &human("cli", "alice"))
            .unwrap()
            .continue_value()
            .expect("input loading completed")
            .image()
            .identity(),
        identity
    );
}

#[test]
fn aliased_input_memory_refusal_keeps_the_project_empty_and_allows_a_later_small_load() {
    use precision_pass_host::{PassFailure, PassFailureKind, PassStop};
    use precision_resource_bounds::{ResourceBound, ResourceBoundError};
    use std::error::Error;
    let workspace = Workspace::new();
    let mut bytes = precision_fixtures::import_thunk_image();
    bytes.resize(0x2200, 0);
    bytes[0x180..0x184].copy_from_slice(&0x2000_u32.to_le_bytes());
    bytes[0x188..0x18c].copy_from_slice(&0x2000_u32.to_le_bytes());
    bytes[0x300..0x304].copy_from_slice(&0x2300_u32.to_le_bytes());
    bytes[0x310..0x314].copy_from_slice(&0x2300_u32.to_le_bytes());
    bytes[0x382..0x1382].fill(b'x');
    bytes[0x1382] = 0;
    for index in 0..8 {
        bytes[0x1500 + index * 4..0x1504 + index * 4].copy_from_slice(&0x1180_u32.to_le_bytes());
    }
    let refused = workspace.root().join("aliased.exe");
    std::fs::write(&refused, &bytes).unwrap();
    let operations = workspace.operations_with(
        precision_operations::OperationsConfig::builder()
            .bounds(ResourceBounds::builder().pass_memory_bytes(8192).build())
            .build(),
    );
    let error = operations
        .load_input(&refused, &human("cli", "alice"))
        .unwrap_err();
    let pass = error
        .source()
        .unwrap()
        .downcast_ref::<PassFailure>()
        .unwrap();
    assert!(matches!(
        pass.kind(),
        PassFailureKind::Stopped(PassStop::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            ..
        }))
    ));
    let kind = pass
        .source()
        .unwrap()
        .downcast_ref::<PassFailureKind>()
        .unwrap();
    let stop = kind.source().unwrap().downcast_ref::<PassStop>().unwrap();
    assert!(
        stop.source()
            .unwrap()
            .downcast_ref::<ResourceBoundError>()
            .is_some()
    );
    let status = operations.status().unwrap();
    assert_eq!(status.inputs(), [] as [InputIdentity; 0]);
    assert!(status.journal_sequence().is_none());
    let (small, identity) = workspace.write_image("later-small.exe");
    assert_eq!(
        operations
            .load_input(&small, &human("cli", "alice"))
            .unwrap()
            .continue_value()
            .expect("input loading completed")
            .image()
            .identity(),
        identity
    );
}
