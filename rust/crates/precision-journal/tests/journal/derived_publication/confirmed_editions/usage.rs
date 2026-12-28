use std::collections::BTreeMap;

use precision_store::KeyValue;

use super::{Project, PublicationOutcome, all_table_rows, publish};

pub(super) fn row_bytes(rows: &BTreeMap<String, Vec<KeyValue>>) -> u64 {
    rows.values()
        .flatten()
        .map(|row| (row.key().len() + row.value().len()) as u64)
        .sum()
}

pub(super) fn payload_bytes(rows: &BTreeMap<String, Vec<KeyValue>>) -> u64 {
    rows.iter()
        .filter(|(table, _)| {
            [
                "derived-items-",
                "derived-owners-",
                "derived-elements-",
                "derived-namespaces-",
            ]
            .iter()
            .any(|prefix| table.starts_with(prefix))
        })
        .flat_map(|(table, rows)| {
            rows.iter().filter(move |row| {
                !table.starts_with("derived-namespaces-")
                    || row.key().len() == super::IMMUTABLE_SOURCE_KEY_BYTES
            })
        })
        .map(|row| (row.key().len() + row.value().len()) as u64)
        .sum()
}

#[test]
fn public_usage_counts_both_drift_editions_and_partitions_original_bytes_without_false_invalid_headers()
 {
    let project = Project::new();
    let initial = project
        .journal
        .catalog_usage()
        .unwrap()
        .continue_value()
        .expect("catalogue usage completed");
    assert_eq!(initial.namespaces, 0);
    assert_eq!(initial.physical_headers, 0);
    let (project, initial_rows) = project.read_closed(all_table_rows);
    let (_, first) = publish(&project.journal, "usage-editions", 0x20);
    assert!(matches!(first, PublicationOutcome::Stored { .. }));
    let baseline = project
        .journal
        .catalog_usage()
        .unwrap()
        .continue_value()
        .expect("catalogue usage completed");
    assert_eq!(baseline.namespaces, 1);
    assert_eq!(baseline.physical_headers, 1);
    let (project, baseline_rows) = project.read_closed(all_table_rows);
    assert_eq!(baseline.namespace_bytes, payload_bytes(&baseline_rows));
    assert_eq!(
        baseline.actual_bytes() - initial.actual_bytes(),
        row_bytes(&baseline_rows) - row_bytes(&initial_rows)
    );

    let (_, divergent) = publish(&project.journal, "usage-editions", 0x21);
    assert!(matches!(divergent, PublicationOutcome::Excluded { .. }));
    let drift = project
        .journal
        .catalog_usage()
        .unwrap()
        .continue_value()
        .expect("catalogue usage completed");
    assert_eq!(drift.namespaces, 1);
    assert_eq!(drift.physical_headers, 2);
    assert_eq!(drift.header_rows(), 2);
    assert_eq!(drift.historical_headers, 0);
    assert_eq!(drift.invalid_headers, 0);
    let (project, drift_rows) = project.read_closed(all_table_rows);
    assert_eq!(drift.namespace_bytes, payload_bytes(&drift_rows));
    assert_eq!(
        drift.actual_bytes() - baseline.actual_bytes(),
        row_bytes(&drift_rows) - row_bytes(&baseline_rows)
    );
    assert_eq!(
        project
            .journal
            .catalog_usage()
            .unwrap()
            .continue_value()
            .expect("catalogue usage completed"),
        drift
    );
    let lowered = project.reopened_with_bounds(
        precision_resource_bounds::ResourceBounds::builder()
            .derived_cache_count(1)
            .build(),
    );
    let preserved = lowered
        .journal
        .catalog_usage()
        .unwrap()
        .continue_value()
        .expect("catalogue usage completed");
    assert_eq!(preserved, drift);
    assert_eq!(
        preserved.exceeded(lowered.journal.bounds()),
        [precision_journal::CatalogFigure::Namespaces]
    );
}
