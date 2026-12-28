use precision_project_format::{
    ManifestError, ManifestMergeRecords, ManifestMergeRecordsError, MergeEvidence, MergeRecord,
    MergeRecordError, ProjectManifest, RecordError, encode_record,
};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

use crate::common::{merge_provenance, merge_record, selected_analysis};

fn selection_record() -> MergeRecord {
    let selected = selected_analysis(b"manifest conflict", "review author");
    MergeRecord::builder()
        .merge(MergeEvidence::SelectedAnalysis {
            namespace: selected.namespace,
            base: Some(Box::new(selected.clone())),
            values: vec![None, Some(selected)],
        })
        .bounds(&ResourceBounds::default())
        .build()
        .unwrap()
}

#[test]
fn a_contested_manifest_retains_its_complete_evidence_in_canonical_bytes() {
    let bytes = manifest_bytes(serde_json::to_value([selection_record()]).unwrap());
    let read = ProjectManifest::parse(&bytes, &ResourceBounds::default()).unwrap();
    assert_eq!(read.to_bytes().unwrap(), bytes);
    assert_eq!(read.merge_records().records(), [selection_record()]);
}

fn manifest_bytes(records: serde_json::Value) -> Vec<u8> {
    let mut manifest = serde_json::to_value(ProjectManifest::builder().build()).unwrap();
    manifest
        .as_object_mut()
        .unwrap()
        .insert("merge_records".into(), records);
    let mut bytes = encode_record(&manifest).unwrap();
    bytes.push(b'\n');
    bytes
}

#[test]
fn empty_evidence_preserves_exact_historical_manifest_bytes() {
    let original = ProjectManifest::builder().build();
    let bytes = original.to_bytes().unwrap();
    let extended = original
        .clone()
        .with_merge_records(ManifestMergeRecords::new(vec![]).unwrap());
    assert!(extended.merge_records().is_empty());
    assert_eq!(extended.to_bytes().unwrap(), bytes);
    assert_eq!(
        ProjectManifest::parse(&bytes, &ResourceBounds::default()).unwrap(),
        original
    );
    assert!(matches!(
        ProjectManifest::parse(
            &manifest_bytes(serde_json::json!([])),
            &ResourceBounds::default()
        ),
        Err(ManifestError::Record(RecordError::NotCanonical))
    ));
}

#[test]
fn duplicate_manifest_evidence_unions_complete_provenance() {
    let build = |merge| {
        MergeRecord::builder()
            .merge(selection_record().evidence().clone())
            .provenance(vec![merge_provenance(merge)])
            .bounds(&ResourceBounds::default())
            .build()
            .unwrap()
    };
    let first = build('c');
    let second = build('d');
    let forward =
        ManifestMergeRecords::new(vec![first.clone(), second.clone(), first.clone()]).unwrap();
    let reverse = ManifestMergeRecords::new(vec![second, first]).unwrap();
    assert_eq!(forward, reverse);
    assert_eq!(forward.records().len(), 1);
    assert_eq!(forward.records()[0].provenance().len(), 2);
    let manifest = ProjectManifest::builder().merge_records(forward).build();
    assert_eq!(
        ProjectManifest::parse(&manifest.to_bytes().unwrap(), &ResourceBounds::default()).unwrap(),
        manifest
    );
}

#[test]
fn entity_evidence_is_refused_at_construction_and_serde_boundaries() {
    let entity = merge_record(0x1000, vec![]);
    assert!(matches!(
        ManifestMergeRecords::new(vec![entity.clone()]),
        Err(ManifestMergeRecordsError::EntitySubject { .. })
    ));
    assert!(
        serde_json::from_value::<ManifestMergeRecords>(serde_json::to_value([entity]).unwrap())
            .is_err()
    );
}

#[test]
fn record_size_is_admitted_before_decoding_manifest_evidence() {
    let record = selection_record();
    let size = record
        .to_bytes_bounded(&ResourceBounds::default())
        .unwrap()
        .len();
    let limited = ResourceBounds::builder()
        .project_record_size_bytes(u64::try_from(size - 1).unwrap())
        .build();
    let manifest = ProjectManifest::builder()
        .merge_records(ManifestMergeRecords::new(vec![record]).unwrap())
        .build();
    let is_size = |error| match error {
        ManifestError::MergeRecords(source) => matches!(
            source.as_ref(),
            ManifestMergeRecordsError::Record(MergeRecordError::Bound(
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::ProjectRecordSize,
                    ..
                }
            ))
        ),
        _ => false,
    };
    assert!(is_size(manifest.to_bytes_bounded(&limited).unwrap_err()));
    assert!(is_size(
        ProjectManifest::parse(&manifest.to_bytes().unwrap(), &limited).unwrap_err()
    ));
    let malformed = serde_json::json!([{"unexpected": "x".repeat(size)}]);
    assert!(is_size(
        ProjectManifest::parse(&manifest_bytes(malformed), &limited).unwrap_err()
    ));
}

#[test]
fn bounded_manifest_errors_expose_each_original_typed_cause() {
    use std::error::Error;

    let manifest = ProjectManifest::builder()
        .merge_records(ManifestMergeRecords::new(vec![selection_record()]).unwrap())
        .build();
    let error = manifest
        .to_bytes_bounded(
            &ResourceBounds::builder()
                .project_record_size_bytes(1)
                .build(),
        )
        .unwrap_err();
    let collection = error.source().unwrap();
    assert!(collection.is::<ManifestMergeRecordsError>());
    let record = collection.source().unwrap();
    assert!(record.is::<MergeRecordError>());
    assert!(record.source().unwrap().is::<ResourceBoundError>());
}

#[test]
fn record_count_is_admitted_before_decoding_manifest_evidence() {
    let limited = ResourceBounds::builder().project_record_count(1).build();
    let bytes = manifest_bytes(serde_json::json!([false, false]));
    assert!(matches!(
        ProjectManifest::parse(&bytes, &limited),
        Err(ManifestError::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::ProjectRecordCount,
            ..
        }))
    ));
    let first = selection_record();
    let mut evidence = first.evidence().clone();
    if let MergeEvidence::SelectedAnalysis { base, .. } = &mut evidence {
        *base = None;
    }
    let second = MergeRecord::builder()
        .merge(evidence)
        .bounds(&ResourceBounds::default())
        .build()
        .unwrap();
    let manifest = ProjectManifest::builder()
        .merge_records(ManifestMergeRecords::new(vec![first, second]).unwrap())
        .build();
    assert_eq!(manifest.merge_records().records().len(), 2);
    assert!(matches!(manifest.to_bytes_bounded(&limited),
        Err(ManifestError::MergeRecords(source)) if matches!(source.as_ref(), ManifestMergeRecordsError::Record(MergeRecordError::Bound(ResourceBoundError::LimitReached { bound: ResourceBound::ProjectRecordCount, .. })))));
}

#[test]
fn duplicate_record_lines_are_not_silently_normalized_on_read() {
    let record = selection_record();
    let bytes = manifest_bytes(serde_json::to_value([record.clone(), record]).unwrap());
    assert!(matches!(
        ProjectManifest::parse(&bytes, &ResourceBounds::default()),
        Err(ManifestError::Record(RecordError::NotCanonical))
    ));
}
