use precision_attribution::TrackingLevel;
use precision_project_format::{ConflictFile, ConflictFileError, RecordError, RecordFileError};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use proptest::prelude::*;

use crate::common::conflict_review;

fn file(authors: &[&str]) -> ConflictFile {
    let review = conflict_review(0x1000, "alice", TrackingLevel::Complete);
    ConflictFile::new(
        review.conflict().id(),
        authors
            .iter()
            .map(|author| conflict_review(0x1000, author, TrackingLevel::Complete)),
    )
    .unwrap()
}

#[test]
fn complete_evidence_and_original_tracking_round_trip_in_canonical_order() {
    let review = conflict_review(0x1000, "alice", TrackingLevel::Complete);
    let reviews: Vec<_> = [
        TrackingLevel::Complete,
        TrackingLevel::Reduced,
        TrackingLevel::Minimal,
    ]
    .into_iter()
    .map(|level| conflict_review(0x1000, "alice", level))
    .collect();
    let file = ConflictFile::new(review.conflict().id(), reviews.clone()).unwrap();
    let bytes = file.to_bytes().unwrap();
    assert_eq!(file.conflict(), review.conflict().id());
    assert_eq!(file.path().conflict(), review.conflict().id());
    assert!(!file.is_empty());
    assert_eq!(file.acknowledgements().len(), 3);
    for review in reviews {
        assert!(file.acknowledgements().contains(&review));
        assert_eq!(review.claims().len(), 2);
    }
    let restored =
        ConflictFile::parse(file.conflict(), &bytes, &ResourceBounds::default()).unwrap();
    assert_eq!(restored, file);
    assert_eq!(restored.to_bytes().unwrap(), bytes);
    let lines: Vec<_> = bytes
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
        .collect();
    assert!(lines.iter().is_sorted_by(|left, right| left < right));
}

#[test]
fn an_empty_review_set_has_no_canonical_file() {
    let full = file(&["alice"]);
    let empty = ConflictFile::empty(full.conflict());
    assert!(empty.is_empty());
    assert_eq!(empty.acknowledgements(), []);
    assert_eq!(empty.to_bytes().unwrap(), [] as [u8; 0]);
    assert_eq!(ConflictFile::new(full.conflict(), []).unwrap(), empty);
    assert!(matches!(
        ConflictFile::parse(full.conflict(), b"", &ResourceBounds::default()),
        Err(ConflictFileError::File(RecordFileError::Empty))
    ));
}

#[test]
fn foreign_records_duplicates_and_reordered_lines_are_refused() {
    let full = file(&["alice", "bob"]);
    let foreign = conflict_review(0x2000, "alice", TrackingLevel::Complete);
    assert!(matches!(
        ConflictFile::new(full.conflict(), [foreign.clone()]),
        Err(ConflictFileError::ForeignConflict { line: 0, .. })
    ));
    let foreign_bytes = ConflictFile::new(foreign.conflict().id(), [foreign])
        .unwrap()
        .to_bytes()
        .unwrap();
    assert!(matches!(
        ConflictFile::parse(full.conflict(), &foreign_bytes, &ResourceBounds::default()),
        Err(ConflictFileError::ForeignConflict { line: 1, .. })
    ));
    let bytes = full.to_bytes().unwrap();
    let lines: Vec<_> = bytes.split_inclusive(|byte| *byte == b'\n').collect();
    for damaged in [vec![lines[0], lines[0]], vec![lines[1], lines[0]]] {
        assert!(matches!(
            ConflictFile::parse(
                full.conflict(),
                &damaged.concat(),
                &ResourceBounds::default()
            ),
            Err(ConflictFileError::OutOfOrder { line: 2 })
        ));
    }
}

#[test]
fn framing_canonical_spelling_and_forged_participants_are_refused() {
    let full = file(&["alice"]);
    let bytes = full.to_bytes().unwrap();
    let bounds = ResourceBounds::default();
    assert!(matches!(
        ConflictFile::parse(full.conflict(), &bytes[..bytes.len() - 1], &bounds),
        Err(ConflictFileError::File(
            RecordFileError::MissingFinalNewline
        ))
    ));
    let mut blank = bytes.clone();
    blank.push(b'\n');
    assert!(matches!(
        ConflictFile::parse(full.conflict(), &blank, &bounds),
        Err(ConflictFileError::File(RecordFileError::BlankLine {
            line: 2
        }))
    ));
    let mut alternate = vec![b' '];
    alternate.extend_from_slice(&bytes);
    assert!(matches!(
        ConflictFile::parse(full.conflict(), &alternate, &bounds),
        Err(ConflictFileError::File(RecordFileError::Record {
            line: 1,
            source: RecordError::NotCanonical
        }))
    ));
    let mut forged = serde_json::to_value(&full.acknowledgements()[0]).unwrap();
    forged["claims"] = serde_json::json!([]);
    let mut damaged = serde_json::to_vec(&forged).unwrap();
    damaged.push(b'\n');
    assert!(matches!(
        ConflictFile::parse(full.conflict(), &damaged, &bounds),
        Err(ConflictFileError::File(RecordFileError::Record {
            line: 1,
            source: RecordError::Malformed(_)
        }))
    ));
}

#[test]
fn reader_and_writer_share_exact_file_record_and_count_budgets() {
    let full = file(&["alice", "bob"]);
    let bytes = full.to_bytes().unwrap();
    let size = bytes.len() as u64;
    let record = bytes
        .split(|byte| *byte == b'\n')
        .map(|line| line.len() as u64)
        .max()
        .unwrap();
    let exact = ResourceBounds::builder()
        .project_file_size_bytes(size)
        .project_record_size_bytes(record)
        .project_record_count(2)
        .build();
    assert_eq!(full.to_bytes_bounded(&exact).unwrap(), bytes);
    assert_eq!(
        ConflictFile::parse(full.conflict(), &bytes, &exact).unwrap(),
        full
    );
    for (bound, small) in [
        (
            ResourceBound::ProjectFileSize,
            ResourceBounds::builder()
                .project_file_size_bytes(size - 1)
                .build(),
        ),
        (
            ResourceBound::ProjectRecordSize,
            ResourceBounds::builder()
                .project_record_size_bytes(record - 1)
                .build(),
        ),
        (
            ResourceBound::ProjectRecordCount,
            ResourceBounds::builder().project_record_count(1).build(),
        ),
    ] {
        for refused in [
            full.to_bytes_bounded(&small).map(|_| ()),
            ConflictFile::parse(full.conflict(), &bytes, &small).map(|_| ()),
        ] {
            assert!(
                matches!(refused, Err(ConflictFileError::File(RecordFileError::Bound(
                ResourceBoundError::LimitReached { bound: found, .. }))) if found == bound)
            );
        }
    }
}

proptest! {
    #[test]
    fn arrival_order_and_exact_repetition_do_not_change_review_bytes(authors in prop::collection::vec(0u8..3, 0..20)) {
        let names = ["alice", "bob", "carol"];
        let offered: Vec<_> = authors.iter().map(|index| names[*index as usize]).collect();
        let actual = file(&offered);
        let expected: Vec<_> = (0u8..3).filter(|index| authors.contains(index)).map(|index| names[index as usize]).collect();
        prop_assert_eq!(actual, file(&expected));
    }
}

#[test]
fn semantic_review_merge_preserves_concurrent_additions_and_explicit_deletion() {
    use precision_project_format::{ConflictMerge, FileMerge};
    let base = file(&["alice"]);
    let ours = file(&["bob"]);
    let theirs = file(&["alice", "carol"]);
    let expected = file(&["bob", "carol"]);
    let merged = ConflictMerge::merge(Some(&base), &ours, &theirs).unwrap();
    assert_eq!(merged.merged(), &expected);
    let driver = FileMerge::merge(
        &base.path().relative_path(),
        &base.to_bytes().unwrap(),
        &ours.to_bytes().unwrap(),
        &theirs.to_bytes().unwrap(),
        &ResourceBounds::default(),
    )
    .unwrap();
    assert_eq!(driver.bytes(), expected.to_bytes().unwrap());
    assert!(!driver.conflicted());
    assert_eq!(
        ConflictMerge::merge(Some(&base), &base, &ours)
            .unwrap()
            .merged(),
        &ours
    );
    assert_eq!(
        ConflictMerge::merge(None, &ours, &theirs).unwrap().merged(),
        &file(&["alice", "bob", "carol"])
    );
    assert_eq!(
        ConflictMerge::merge(Some(&base), &ConflictFile::empty(base.conflict()), &base)
            .unwrap()
            .merged(),
        &file(&[])
    );
}

#[test]
fn review_merge_refuses_foreign_identity_damaged_versions_and_output_growth() {
    use precision_project_format::{ConflictMerge, FileMerge, MergeError, MergeSide};
    let ours = file(&["alice"]);
    let theirs = file(&["bob"]);
    let foreign = conflict_review(0x2000, "alice", TrackingLevel::Complete);
    let foreign = ConflictFile::new(foreign.conflict().id(), [foreign]).unwrap();
    assert!(matches!(
        ConflictMerge::merge(None, &ours, &foreign),
        Err(MergeError::ConflictMismatch)
    ));
    assert!(matches!(
        ConflictMerge::merge(Some(&foreign), &ours, &theirs),
        Err(MergeError::ConflictMismatch)
    ));
    let path = ours.path().relative_path();
    let bounds = ResourceBounds::builder().project_record_count(1).build();
    assert!(matches!(
        FileMerge::merge(&path, b"", &ours.to_bytes().unwrap(), b"broken\n", &bounds),
        Err(MergeError::Conflict {
            side: MergeSide::Theirs,
            ..
        })
    ));
    assert!(matches!(
        FileMerge::merge(
            &path,
            b"",
            &ours.to_bytes().unwrap(),
            &theirs.to_bytes().unwrap(),
            &bounds
        ),
        Err(MergeError::WriteConflict(ConflictFileError::File(
            RecordFileError::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::ProjectRecordCount,
                ..
            })
        )))
    ));
}

#[test]
fn immutable_review_presence_follows_the_three_way_set_truth_table() {
    use precision_project_format::ConflictMerge;
    for (base, ours, theirs, expected) in [
        (false, false, false, false),
        (false, false, true, true),
        (false, true, false, true),
        (false, true, true, true),
        (true, false, false, false),
        (true, false, true, false),
        (true, true, false, false),
        (true, true, true, true),
    ] {
        let side = |present| if present { file(&["alice"]) } else { file(&[]) };
        let (base, ours, theirs) = (side(base), side(ours), side(theirs));
        let forward = ConflictMerge::merge(Some(&base), &ours, &theirs).unwrap();
        let reverse = ConflictMerge::merge(Some(&base), &theirs, &ours).unwrap();
        assert_eq!(forward.merged(), &side(expected));
        assert_eq!(forward, reverse);
    }
}

#[test]
fn typed_resolution_actions_preserve_previous_bytes_and_canonical_review_history() {
    use precision_claims::{
        Claim, ClaimContent, ClaimDecision, ConflictAcknowledgement, ConflictResolutionAction,
    };
    use precision_project_format::{ConflictMerge, encode_record};
    let review = conflict_review(0x1000, "alice", TrackingLevel::Complete);
    let previous = serde_json::json!({"conflict":review.conflict(),"policy":review.policy(),"claims":review.claims(),"reviewed_by":review.reviewed_by()});
    assert_eq!(
        encode_record(&review).unwrap(),
        encode_record(&previous).unwrap()
    );
    let original = review.claims()[0].content();
    let claim = Claim::new(
        ClaimContent::builder()
            .bounds(&precision_resource_bounds::ResourceBounds::default())
            .element(original.element())
            .value(original.value().clone())
            .source(precision_claims::SourceClass::HumanDecision)
            .producer(original.producer().clone())
            .attribution(review.reviewed_by().clone())
            .evidence(original.evidence())
            .decision(
                ClaimDecision::builder()
                    .conflict(review.conflict().id())
                    .predecessors(review.conflict().claims().to_vec())
                    .build()
                    .unwrap(),
            )
            .build()
            .unwrap(),
    );
    let applied = ConflictAcknowledgement::builder()
        .conflict(review.conflict().clone())
        .policy(review.policy().clone())
        .claims(review.claims().to_vec())
        .reviewed_by(review.reviewed_by().clone())
        .resolution(ConflictResolutionAction::Claims {
            claims: vec![claim],
        })
        .build()
        .unwrap();
    let before = ConflictFile::new(review.conflict().id(), [review.clone()]).unwrap();
    let after =
        ConflictFile::new(review.conflict().id(), [review, applied.clone(), applied]).unwrap();
    let bytes = after.to_bytes().unwrap();
    assert_eq!(after.acknowledgements().len(), 2);
    assert_eq!(
        ConflictFile::parse(after.conflict(), &bytes, &ResourceBounds::default()).unwrap(),
        after
    );
    assert_eq!(
        ConflictMerge::merge(Some(&before), &before, &after)
            .unwrap()
            .merged(),
        &after
    );
    assert_eq!(after.to_bytes().unwrap(), bytes);
}
