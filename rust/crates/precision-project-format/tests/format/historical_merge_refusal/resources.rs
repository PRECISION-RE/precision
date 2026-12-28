use precision_project_format::{
    HistoricalMergeAttempt, HistoricalMergeAttemptError, HistoricalMergeError, MergeEvidence,
    MergeRecordError,
};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

use super::common::{attempt, history};
use crate::common::path_of;
use crate::history_fixture::{GraphRepository, entity};

#[test]
fn oversized_real_input_records_exact_values_and_retries_with_raised_bounds() {
    let repository = GraphRepository::new();
    let bytes = entity(&(0..32).collect::<Vec<_>>());
    let merge = history(&repository, &path_of(0x1000), [&bytes; 4]);
    let size = u64::try_from(bytes.len()).unwrap();
    let bounds = ResourceBounds::builder()
        .project_file_size_bytes(size - 1)
        .build();
    let HistoricalMergeAttempt::NotEvaluable(refusal) =
        attempt(&repository.connector, &merge, &bounds).unwrap()
    else {
        panic!("oversized input was evaluated");
    };
    assert!(
        matches!(refusal.record().evidence(), MergeEvidence::NotEvaluable { resource: Some(ResourceBoundError::LimitReached { bound: ResourceBound::ProjectFileSize, limit, attempted }), .. } if *limit == size - 1 && *attempted == size)
    );
    assert!(matches!(
        refusal.error(),
        HistoricalMergeError::FileRead { .. }
    ));
    assert!(matches!(
        attempt(&repository.connector, &merge, &ResourceBounds::default()).unwrap(),
        HistoricalMergeAttempt::Evaluated(_)
    ));
}

#[test]
fn refusal_record_has_its_own_exact_full_size_and_count_admission() {
    let repository = GraphRepository::new();
    let bytes = entity(&[0]);
    let merge = history(
        &repository,
        &path_of(0x1000),
        [&bytes, &bytes, &bytes, b"malformed\n"],
    );
    let HistoricalMergeAttempt::NotEvaluable(initial) =
        attempt(&repository.connector, &merge, &ResourceBounds::default()).unwrap()
    else {
        panic!("malformed input was evaluated");
    };
    let canonical = initial
        .record()
        .to_bytes_bounded(&ResourceBounds::default())
        .unwrap();
    let size = u64::try_from(canonical.len()).unwrap();
    let bounds = ResourceBounds::builder()
        .project_record_size_bytes(size - 1)
        .build();
    let error = attempt(&repository.connector, &merge, &bounds).unwrap_err();
    assert!(
        matches!(error, HistoricalMergeAttemptError::Record { evaluation, source, .. } if matches!(evaluation.as_ref(), HistoricalMergeError::FileEvaluation { .. }) && matches!(source.as_ref(), MergeRecordError::Bound(ResourceBoundError::LimitReached { bound: ResourceBound::ProjectRecordSize, .. })))
    );
    let bounds = ResourceBounds::builder()
        .project_record_size_bytes(size)
        .build();
    let HistoricalMergeAttempt::NotEvaluable(exact) =
        attempt(&repository.connector, &merge, &bounds).unwrap()
    else {
        panic!("malformed input was evaluated");
    };
    assert_eq!(exact.record().to_bytes_bounded(&bounds).unwrap(), canonical);
    let bounds = ResourceBounds::builder().project_record_count(0).build();
    assert!(
        matches!(attempt(&repository.connector, &merge, &bounds), Err(HistoricalMergeAttemptError::Record { source, .. }) if matches!(source.as_ref(), MergeRecordError::Bound(ResourceBoundError::LimitReached { bound: ResourceBound::ProjectRecordCount, limit: 0, attempted: 1 })))
    );
}
