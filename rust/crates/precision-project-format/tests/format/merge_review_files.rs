use precision_claims::{ConflictId, Policy};
use precision_project_format::{
    ConflictFile, ConflictPath, MergeResolution, MergeReviewError, MergeReviewFile,
    MergeReviewFileError, MergeReviewPath, MergeReviewPathError, RecordFileError, encode_record,
};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

use crate::common::{merge_record, merge_review};

#[test]
fn merge_review_files_are_imported_by_the_real_tree_reader() {
    use precision_project_format::{ProjectFile, ProjectManifest, TreeReader, replace_file};

    let record = merge_record(0x1000, vec![]);
    let identity = record.identity().unwrap();
    let file =
        MergeReviewFile::new(identity, [merge_review(record, "reviewer", None).unwrap()]).unwrap();
    let directory = tempfile::tempdir().unwrap();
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
    let bounds = ResourceBounds::default();
    let imported = TreeReader::new(&bounds).read(directory.path()).unwrap();
    assert_eq!(imported.rejected().len(), 0);
    assert_eq!(
        imported.merge_reviews(),
        &std::collections::BTreeMap::from([(identity, file)])
    );
}

#[test]
fn paths_keep_the_full_merge_identity_in_their_own_review_namespace() {
    use std::error::Error;
    let identity = merge_record(0x1000, vec![]).identity().unwrap();
    let path = MergeReviewPath::for_record(identity);
    assert_eq!(path.record(), identity);
    assert_eq!(
        path.relative_path(),
        format!("precision/conflicts/merge/{identity}.jsonl")
    );
    assert_eq!(MergeReviewPath::parse(&path.relative_path()).unwrap(), path);
    assert_eq!(
        precision_project_format::ProjectFile::classify(&path.relative_path()).unwrap(),
        precision_project_format::ProjectFile::MergeReview(path)
    );
    assert!(ConflictPath::parse(&path.relative_path()).is_err());
    for invalid in [
        format!("precision/conflicts/{identity}.jsonl"),
        format!("precision/conflicts/merge/../{identity}.jsonl"),
        format!("/precision/conflicts/merge/{identity}.jsonl"),
    ] {
        assert!(matches!(
            MergeReviewPath::parse(&invalid),
            Err(MergeReviewPathError::NotAMergeReviewPath { .. })
        ));
    }
    assert!(matches!(
        MergeReviewPath::parse(&format!("precision/conflicts/merge/{identity}.json")),
        Err(MergeReviewPathError::FileExtension { .. })
    ));
    let error = MergeReviewPath::parse("precision/conflicts/merge/INVALID.jsonl").unwrap_err();
    assert!(matches!(error, MergeReviewPathError::Identifier { .. }));
    assert!(error.source().unwrap().source().is_some());
}

#[test]
fn distinct_reviewers_survive_canonical_set_normalization_and_exact_roundtrip() {
    let record = merge_record(0x1000, vec![]);
    let identity = record.identity().unwrap();
    let first = merge_review(record.clone(), "first reviewer", None).unwrap();
    let second = merge_review(
        record,
        "second reviewer",
        Some(MergeResolution::Claim {
            state: precision_project_format::ClaimState::Absent,
        }),
    )
    .unwrap();
    let file =
        MergeReviewFile::new(identity, [first.clone(), second.clone(), first.clone()]).unwrap();
    let reversed = MergeReviewFile::new(identity, [second, first]).unwrap();
    assert_eq!(file, reversed);
    assert!(!file.is_empty());
    assert_eq!(file.record(), identity);
    assert_eq!(file.path(), MergeReviewPath::for_record(identity));
    assert_eq!(file.reviews().len(), 2);
    let bytes = file.to_bytes_bounded(&ResourceBounds::default()).unwrap();
    assert_eq!(bytes, file.to_bytes().unwrap());
    assert_eq!(
        MergeReviewFile::parse(identity, &bytes, &ResourceBounds::default()).unwrap(),
        file
    );
    let arbitration_id: ConflictId = identity.to_string().parse().unwrap();
    assert!(ConflictFile::parse(arbitration_id, &bytes, &ResourceBounds::default()).is_err());
}

#[test]
fn an_empty_merge_review_set_has_no_canonical_file() {
    let identity = merge_record(0x1000, vec![]).identity().unwrap();
    let file = MergeReviewFile::empty(identity);
    assert!(file.is_empty());
    assert_eq!(file.reviews(), []);
    assert_eq!(file.to_bytes().unwrap().as_slice(), b"");
    assert_eq!(MergeReviewFile::new(identity, []).unwrap(), file);
    assert!(matches!(
        MergeReviewFile::parse(identity, b"", &ResourceBounds::default()),
        Err(MergeReviewFileError::File(RecordFileError::Empty))
    ));
}

#[test]
fn a_foreign_review_is_refused_with_its_exact_identity_and_line() {
    let record = merge_record(0x1000, vec![]);
    let expected = record.identity().unwrap();
    let foreign = merge_record(0x2000, vec![]);
    let found = foreign.identity().unwrap();
    let review = merge_review(foreign, "reviewer", None).unwrap();
    assert!(
        matches!(MergeReviewFile::new(expected, [review.clone()]), Err(MergeReviewFileError::ForeignRecord { line: 0, expected: offered, found: actual }) if offered == expected && actual == found)
    );
    let mut bytes = review.to_bytes_bounded(&ResourceBounds::default()).unwrap();
    bytes.push(b'\n');
    assert!(
        matches!(MergeReviewFile::parse(expected, &bytes, &ResourceBounds::default()), Err(MergeReviewFileError::ForeignRecord { line: 1, expected: offered, found: actual }) if offered == expected && actual == found)
    );
}

#[test]
fn duplicate_and_descending_review_lines_are_refused_instead_of_repaired() {
    let record = merge_record(0x1000, vec![]);
    let identity = record.identity().unwrap();
    let file = MergeReviewFile::new(
        identity,
        [
            merge_review(record.clone(), "first", None).unwrap(),
            merge_review(record, "second", None).unwrap(),
        ],
    )
    .unwrap();
    let bytes = file.to_bytes().unwrap();
    let lines: Vec<_> = bytes.split_inclusive(|byte| *byte == b'\n').collect();
    let duplicate = [lines[0], lines[0]].concat();
    let descending = [lines[1], lines[0]].concat();
    for invalid in [duplicate, descending] {
        assert!(matches!(
            MergeReviewFile::parse(identity, &invalid, &ResourceBounds::default()),
            Err(MergeReviewFileError::OutOfOrder { line: 2 })
        ));
    }
}

#[test]
fn complete_review_files_obey_count_and_file_size_budgets_on_both_paths() {
    let record = merge_record(0x1000, vec![]);
    let identity = record.identity().unwrap();
    let file = MergeReviewFile::new(
        identity,
        [
            merge_review(record.clone(), "first", None).unwrap(),
            merge_review(record, "second", None).unwrap(),
        ],
    )
    .unwrap();
    let bytes = file.to_bytes().unwrap();
    for (bounds, expected) in [
        (
            ResourceBounds::builder().project_record_count(1).build(),
            ResourceBound::ProjectRecordCount,
        ),
        (
            ResourceBounds::builder()
                .project_file_size_bytes(u64::try_from(bytes.len() - 1).unwrap())
                .build(),
            ResourceBound::ProjectFileSize,
        ),
    ] {
        assert!(
            matches!(file.to_bytes_bounded(&bounds), Err(MergeReviewFileError::File(RecordFileError::Bound(ResourceBoundError::LimitReached { bound, .. }))) if bound == expected)
        );
        assert!(
            matches!(MergeReviewFile::parse(identity, &bytes, &bounds), Err(MergeReviewFileError::File(RecordFileError::Bound(ResourceBoundError::LimitReached { bound, .. }))) if bound == expected)
        );
    }
}

#[test]
fn invalid_applied_actions_keep_the_original_review_cause_and_line() {
    use std::error::Error;
    let record = merge_record(0x1000, vec![]);
    let identity = record.identity().unwrap();
    let review = merge_review(record, "reviewer", None).unwrap();
    let mut value = serde_json::to_value(review).unwrap();
    value["merge_review"]["resolution"] = serde_json::to_value(MergeResolution::Policy {
        value: Box::new(Policy::default()),
    })
    .unwrap();
    let mut bytes = encode_record(&value).unwrap();
    bytes.push(b'\n');
    let error = MergeReviewFile::parse(identity, &bytes, &ResourceBounds::default()).unwrap_err();
    assert!(
        matches!(&error, MergeReviewFileError::Review { line: 1, source } if matches!(source.as_ref(), MergeReviewError::ResolutionKind { .. }))
    );
    assert!(error.source().unwrap().is::<MergeReviewError>());
}

#[test]
fn file_merge_preserves_additions_and_explicit_removals_without_reopening_reviews() {
    use precision_project_format::FileMerge;

    let record = merge_record(0x1000, vec![]);
    let identity = record.identity().unwrap();
    let original = merge_review(record.clone(), "ancestor reviewer", None).unwrap();
    let first = merge_review(record.clone(), "first reviewer", None).unwrap();
    let second = merge_review(record, "second reviewer", None).unwrap();
    let base = MergeReviewFile::new(identity, [original.clone()]).unwrap();
    let ours = MergeReviewFile::new(identity, [original, first.clone()]).unwrap();
    let theirs = MergeReviewFile::new(identity, [second.clone()]).unwrap();
    let expected = MergeReviewFile::new(identity, [first, second]).unwrap();
    let bounds = ResourceBounds::default();
    let merge = |ours: &MergeReviewFile, theirs: &MergeReviewFile| {
        FileMerge::merge(
            &base.path().relative_path(),
            &base.to_bytes().unwrap(),
            &ours.to_bytes().unwrap(),
            &theirs.to_bytes().unwrap(),
            &bounds,
        )
        .unwrap()
    };
    let forward = merge(&ours, &theirs);
    let reverse = merge(&theirs, &ours);
    assert_eq!(forward, reverse);
    assert!(!forward.conflicted());
    assert_eq!(forward.bytes(), expected.to_bytes().unwrap());
    let empty = MergeReviewFile::empty(identity);
    assert_eq!(merge(&empty, &empty).bytes(), b"");
    assert_eq!(merge(&base, &base).bytes(), base.to_bytes().unwrap());
}

#[test]
fn file_merge_bounds_the_combined_review_output_and_keeps_input_side_causes() {
    use precision_project_format::{FileMerge, MergeError, MergeSide};

    let record = merge_record(0x1000, vec![]);
    let identity = record.identity().unwrap();
    let ours = MergeReviewFile::new(
        identity,
        [merge_review(record.clone(), "first", None).unwrap()],
    )
    .unwrap();
    let theirs =
        MergeReviewFile::new(identity, [merge_review(record, "second", None).unwrap()]).unwrap();
    let one = ResourceBounds::builder().project_record_count(1).build();
    assert!(
        matches!(FileMerge::merge(&ours.path().relative_path(), b"", &ours.to_bytes().unwrap(), &theirs.to_bytes().unwrap(), &one),
        Err(MergeError::WriteMergeReview(source)) if matches!(source.as_ref(), MergeReviewFileError::File(RecordFileError::Bound(ResourceBoundError::LimitReached { bound: ResourceBound::ProjectRecordCount, .. }))))
    );
    assert!(matches!(
        FileMerge::merge(
            &ours.path().relative_path(),
            b"",
            b"malformed\n",
            &theirs.to_bytes().unwrap(),
            &ResourceBounds::default()
        ),
        Err(MergeError::MergeReview {
            side: MergeSide::Ours,
            ..
        })
    ));
}

#[test]
fn tree_import_keeps_other_review_files_and_reports_precise_path_and_content_refusals() {
    use precision_project_format::{
        ProjectFile, ProjectManifest, RejectionReason, TreeReader, replace_file,
    };

    let directory = tempfile::tempdir().unwrap();
    replace_file(
        &directory.path().join(ProjectFile::manifest_path()),
        &ProjectManifest::builder().build().to_bytes().unwrap(),
    )
    .unwrap();
    let record = merge_record(0x1000, vec![]);
    let identity = record.identity().unwrap();
    let file =
        MergeReviewFile::new(identity, [merge_review(record, "reviewer", None).unwrap()]).unwrap();
    replace_file(
        &directory.path().join(file.path().relative_path()),
        &file.to_bytes().unwrap(),
    )
    .unwrap();
    replace_file(
        &directory
            .path()
            .join("precision/conflicts/merge/INVALID.jsonl"),
        &file.to_bytes().unwrap(),
    )
    .unwrap();
    let foreign = merge_record(0x2000, vec![]).identity().unwrap();
    let malformed = MergeReviewPath::for_record(foreign).relative_path();
    replace_file(&directory.path().join(&malformed), b"malformed\n").unwrap();
    let bounds = ResourceBounds::default();
    let imported = TreeReader::new(&bounds).read(directory.path()).unwrap();
    assert_eq!(
        imported.merge_reviews(),
        &std::collections::BTreeMap::from([(identity, file)])
    );
    assert_eq!(imported.rejected().len(), 2);
    assert!(imported.rejected().iter().any(|file| file.path()
        == "precision/conflicts/merge/INVALID.jsonl"
        && matches!(
            file.reason(),
            RejectionReason::MergeReviewPath(MergeReviewPathError::Identifier { .. })
        )));
    assert!(
        imported
            .rejected()
            .iter()
            .any(|file| file.path() == malformed
                && matches!(file.reason(), RejectionReason::MergeReviewContent(_)))
    );
}
