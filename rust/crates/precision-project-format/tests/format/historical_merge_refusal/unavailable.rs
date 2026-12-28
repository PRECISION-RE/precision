use precision_project_format::{
    HistoricalMergeAttempt, HistoricalMergeAttemptError, HistoricalMergeError,
    HistoricalMergeFailure, MergeEvidence,
};
use precision_resource_bounds::ResourceBounds;
use precision_version_control::{DisabledVersionControl, RevisionId};

use super::common::{attempt, history, revision};
use crate::common::path_of;
use crate::history_fixture::{GraphRepository, HistoryProbe, entity};

#[test]
fn unavailable_mismatched_and_nonmerge_metadata_never_fabricate_original_provenance() {
    let absent = revision('a');
    assert!(matches!(
        attempt(&DisabledVersionControl, &absent, &ResourceBounds::default()),
        Err(HistoricalMergeAttemptError::Input(
            HistoricalMergeError::Metadata { .. }
        ))
    ));
    let repository = GraphRepository::new();
    assert!(matches!(
        attempt(&repository.connector, &absent, &ResourceBounds::default()),
        Err(HistoricalMergeAttemptError::Input(
            HistoricalMergeError::Metadata { .. }
        ))
    ));
    let root = repository.commit(&[], &[], 1_700_000_000);
    assert!(matches!(
        attempt(&repository.connector, &root, &ResourceBounds::default()),
        Err(HistoricalMergeAttemptError::Input(
            HistoricalMergeError::NotMerge { parents: 0, .. }
        ))
    ));
    let probe = HistoryProbe::builder()
        .inner(&repository.connector)
        .metadata(repository.metadata(&root))
        .build();
    assert!(
        matches!(attempt(&probe, &absent, &ResourceBounds::default()), Err(HistoricalMergeAttemptError::Input(HistoricalMergeError::MetadataRevision { requested, found })) if requested == absent && found == root)
    );
    assert_eq!(probe.metadata_read_count(), 1);
    assert_eq!(probe.read_count(), 0);
    assert_eq!(probe.walks(), Vec::<RevisionId>::new());
}

#[test]
fn partial_tree_and_missing_real_blob_remain_refused_and_restored_objects_can_retry() {
    let repository = GraphRepository::new();
    let path = path_of(0x1000);
    let bytes = entity(&[0]);
    let merge = history(&repository, &path, [&bytes; 4]);
    let probe = HistoryProbe::builder()
        .inner(&repository.connector)
        .partial_at(merge.clone())
        .build();
    let HistoricalMergeAttempt::NotEvaluable(partial) =
        attempt(&probe, &merge, &ResourceBounds::default()).unwrap()
    else {
        panic!("partial tree was evaluated");
    };
    assert!(
        matches!(partial.record().evidence(), MergeEvidence::NotEvaluable { failure, .. } if matches!(failure.as_ref(), HistoricalMergeFailure::IncompleteTree { revision } if revision == &merge))
    );
    let blob = RevisionId::new(repository.git(&["rev-parse", &format!("{merge}:{path}")])).unwrap();
    repository.remove_object(&blob);
    let HistoricalMergeAttempt::NotEvaluable(missing) =
        attempt(&repository.connector, &merge, &ResourceBounds::default()).unwrap()
    else {
        panic!("missing blob was evaluated");
    };
    assert!(
        matches!(missing.error(), HistoricalMergeError::FileRead { path: found, .. } if found == &path)
    );
    assert_eq!(repository.blob(&bytes), blob.as_str());
    assert!(matches!(
        attempt(&repository.connector, &merge, &ResourceBounds::default()).unwrap(),
        HistoricalMergeAttempt::Evaluated(_)
    ));
}
