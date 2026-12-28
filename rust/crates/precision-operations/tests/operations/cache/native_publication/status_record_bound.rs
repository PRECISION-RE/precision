use super::super::support::{counting_parts, open};
use crate::support::CompleteStatus;
use crate::support::{Workspace, code_address, human};
use precision_binary_model::VirtualAddress;
use precision_fixtures::largest_identity_encoding;
use precision_resource_bounds::ResourceBounds;
use std::sync::{Arc, atomic::AtomicUsize};

const MINIMUM_STRING_CHARACTERS: u32 = 4;
const RECORD_FILE_NAME: &str = "record-bound-catalogue.exe";
const SELECTION_ENTRY_COUNT: usize = 256;

/// Largest record unit of the status: a claim, a read or an attestation.
fn largest_record_unit(status: &CompleteStatus) -> usize {
    let claims = status
        .catalog
        .namespaces
        .values()
        .flat_map(|namespace| namespace.claims().unwrap_or_default());
    let reads = status
        .catalog
        .namespaces
        .values()
        .flat_map(|namespace| namespace.reads().unwrap().observations());
    largest_identity_encoding(claims)
        .max(largest_identity_encoding(reads))
        .max(largest_identity_encoding(&status.attestations))
}

fn bounds_with_record_size(record_size: usize) -> ResourceBounds {
    ResourceBounds::builder()
        .project_record_size_bytes(u64::try_from(record_size).unwrap())
        .build()
}

/// Produces and selects the fixture under `bounds`, then reads the status back under the same bounds.
fn publish_and_select(bounds: ResourceBounds, entries: &[VirtualAddress]) -> CompleteStatus {
    let calls = Arc::new(AtomicUsize::new(0));
    let workspace = Workspace::new();
    let operations = open(&workspace, counting_parts(&calls), bounds);
    let path = workspace.root().join(RECORD_FILE_NAME);
    std::fs::write(&path, precision_fixtures::import_thunk_image()).unwrap();
    let input = operations
        .load_input(&path, &human("native-test", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading must complete")
        .image()
        .identity();
    operations
        .produce_native(input, entries, MINIMUM_STRING_CHARACTERS)
        .unwrap()
        .continue_value()
        .expect("native production must complete");
    let revision = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete")
        .revision();
    operations
        .select_native_analysis(
            input,
            entries,
            MINIMUM_STRING_CHARACTERS,
            revision,
            &human("selection-test", "alice"),
        )
        .unwrap()
        .continue_value()
        .expect("native selection must complete");
    crate::support::complete_status(&operations).unwrap()
}

#[test]
fn status_reads_a_catalogue_larger_than_one_record_under_the_configuration_that_published_it() {
    let measured = publish_and_select(ResourceBounds::default(), &[]);
    let catalogue_bytes = precision_project_format::encode_identity(&measured.catalog)
        .unwrap()
        .len();
    let record_size = largest_record_unit(&measured);
    assert!(
        catalogue_bytes > record_size,
        "the catalogue must exceed one record for the test to exercise its aggregate"
    );

    let bounded = publish_and_select(bounds_with_record_size(record_size), &[]);
    let published = measured.catalog.namespaces.values().next().unwrap();
    let read_back = bounded.catalog.namespaces.values().next().unwrap();
    assert_eq!(
        read_back.claims().unwrap_or_default(),
        published.claims().unwrap_or_default()
    );
}

#[test]
fn status_reads_a_selection_larger_than_one_record_under_the_configuration_that_selected_it() {
    let entries = vec![VirtualAddress::new(code_address()); SELECTION_ENTRY_COUNT];
    let measured = publish_and_select(ResourceBounds::default(), &entries);
    let record_size = largest_record_unit(&measured);
    let selection_bytes = largest_identity_encoding(measured.selected.iter());
    assert!(
        selection_bytes > record_size,
        "the selection must exceed one record for the test to exercise it"
    );

    let bounded = publish_and_select(bounds_with_record_size(record_size), &entries);
    assert_eq!(bounded.selected.len(), 1);
}
