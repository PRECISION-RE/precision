use std::collections::BTreeMap;

use precision_claims::Claim;
use precision_project_format::{
    ClaimState, EntityFile, EntityFileError, MergeEvidence, MergeRecord, ProjectFile,
    ProjectManifest, RecordError, TreeReader, decode_record, replace_file,
};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

use crate::common::{element, merge_provenance, merge_record, numbered_claim};

fn record_file(address: u64, records: Vec<MergeRecord>) -> EntityFile {
    EntityFile::builder()
        .element(element(address))
        .claims([])
        .records(records)
        .build()
        .unwrap()
}

fn record_line(record: &MergeRecord) -> Vec<u8> {
    let mut line = record.to_bytes_bounded(&ResourceBounds::default()).unwrap();
    line.push(b'\n');
    line
}

#[test]
fn a_record_only_entity_exists_and_round_trips_without_becoming_a_claim() {
    let record = merge_record(0x1000, vec![]);
    let file = record_file(0x1000, vec![record.clone()]);
    assert!(!file.is_empty());
    assert_eq!(file.claims(), []);
    assert_eq!(file.records(), std::slice::from_ref(&record));
    let bytes = file.to_bytes_bounded(&ResourceBounds::default()).unwrap();
    assert_eq!(bytes, record_line(&record));
    assert_eq!(
        EntityFile::parse(file.element(), &bytes, &ResourceBounds::default()).unwrap(),
        file
    );
    assert!(matches!(
        decode_record::<Claim>(&bytes[..bytes.len() - 1]),
        Err(RecordError::Malformed(_))
    ));
}

#[test]
fn record_only_entities_are_imported_by_the_real_tree_reader() {
    let bounds = ResourceBounds::default();
    let directory = tempfile::tempdir().unwrap();
    let file = record_file(0x1000, vec![merge_record(0x1000, vec![])]);
    replace_file(
        &directory.path().join(ProjectFile::manifest_path()),
        &ProjectManifest::builder().build().to_bytes().unwrap(),
    )
    .unwrap();
    replace_file(
        &directory.path().join(file.path().relative_path()),
        &file.to_bytes().unwrap(),
    )
    .unwrap();
    let imported = TreeReader::new(&bounds).read(directory.path()).unwrap();
    assert_eq!(imported.rejected().len(), 0);
    assert_eq!(
        imported.entities(),
        &BTreeMap::from([(file.element(), file)])
    );
}

#[test]
fn duplicate_semantic_records_union_their_provenance_without_duplicate_lines() {
    let first = merge_record(0x1000, vec![merge_provenance('c')]);
    let second = merge_record(0x1000, vec![merge_provenance('d')]);
    let left = record_file(0x1000, vec![first.clone(), second.clone(), first.clone()]);
    let right = record_file(0x1000, vec![second, first]);
    assert_eq!(left, right);
    assert_eq!(left.records().len(), 1);
    assert_eq!(left.records()[0].provenance().len(), 2);
    assert_eq!(left.to_bytes().unwrap(), right.to_bytes().unwrap());
}

#[test]
fn claims_stay_before_merge_lines_and_the_combined_count_is_bounded() {
    let claim = numbered_claim(0x1000, 0);
    let record = merge_record(0x1000, vec![]);
    let file = EntityFile::builder()
        .element(element(0x1000))
        .claims([claim.clone()])
        .records(vec![record])
        .build()
        .unwrap();
    let bounds = ResourceBounds::default();
    let bytes = file.to_bytes_bounded(&bounds).unwrap();
    assert_eq!(
        EntityFile::parse(file.element(), &bytes, &bounds).unwrap(),
        file
    );
    let line = bytes.split(|byte| *byte == b'\n').next().unwrap();
    assert_eq!(decode_record::<Claim>(line).unwrap(), claim);
    let one = ResourceBounds::builder().project_record_count(1).build();
    assert!(matches!(
        file.to_bytes_bounded(&one),
        Err(EntityFileError::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::ProjectRecordCount,
            ..
        }))
    ));
    assert!(matches!(
        EntityFile::parse(file.element(), &bytes, &one),
        Err(EntityFileError::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::ProjectRecordCount,
            ..
        }))
    ));
}

#[test]
fn duplicate_or_reversed_record_identities_are_not_silently_repaired_on_read() {
    let record = merge_record(0x1000, vec![]);
    let mut bytes = record_line(&record);
    bytes.extend_from_slice(&record_line(&record));
    assert!(matches!(
        EntityFile::parse(element(0x1000), &bytes, &ResourceBounds::default()),
        Err(EntityFileError::MergeRecordOutOfOrder { line: 2, .. })
    ));
    let other = MergeRecord::builder()
        .merge(MergeEvidence::ClaimDeletion {
            element: element(0x1000),
            claim: numbered_claim(0x1000, 1).id(),
            base: ClaimState::Active,
            kept: ClaimState::Retracted,
        })
        .bounds(&ResourceBounds::default())
        .build()
        .unwrap();
    let mut ordered = [record, other];
    ordered.sort_by_key(|record| record.identity().unwrap());
    let file = record_file(0x1000, ordered.iter().rev().cloned().collect());
    assert_eq!(file.records(), ordered);
    let mut reversed = record_line(&ordered[1]);
    reversed.extend_from_slice(&record_line(&ordered[0]));
    assert!(matches!(
        EntityFile::parse(element(0x1000), &reversed, &ResourceBounds::default()),
        Err(EntityFileError::MergeRecordOutOfOrder { line: 2, .. })
    ));
}

#[test]
fn a_claim_after_the_merge_section_is_refused_at_its_exact_line() {
    let mut bytes = record_line(&merge_record(0x1000, vec![]));
    let claim = numbered_claim(0x1000, 0);
    let claims = EntityFile::builder()
        .element(element(0x1000))
        .claims([claim.clone()])
        .build()
        .unwrap();
    bytes.extend_from_slice(&claims.to_bytes().unwrap());
    assert!(
        matches!(EntityFile::parse(element(0x1000), &bytes, &ResourceBounds::default()), Err(EntityFileError::ClaimAfterMergeRecord { line: 2, claim: refused }) if refused == claim.id())
    );
}

#[test]
fn foreign_merge_subjects_are_refused_before_admission_to_an_entity() {
    let record = merge_record(0x2000, vec![]);
    assert!(
        matches!(EntityFile::builder().element(element(0x1000)).claims([]).records(vec![record.clone()]).build(), Err(EntityFileError::ForeignMergeRecord { line: 0, found: Some(found), .. }) if found == element(0x2000))
    );
    assert!(
        matches!(EntityFile::parse(element(0x1000), &record_line(&record), &ResourceBounds::default()), Err(EntityFileError::ForeignMergeRecord { line: 1, found: Some(found), .. }) if found == element(0x2000))
    );
}
