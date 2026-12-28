use precision_claims::ProducerVersion;
use precision_project_format::{
    HistoricalMergeAttempt, HistoricalMergeAttemptError, MergeEvidence, MergeProvenance,
    MergeRecord,
};
use precision_resource_bounds::ResourceBounds;
use precision_version_control::{RevisionId, VersionControl};

use crate::history_fixture::{GraphRepository, project_commit};

pub(super) fn revision(value: char) -> RevisionId {
    RevisionId::new(value.to_string().repeat(40)).unwrap()
}

pub(super) fn provenance(version: &str) -> MergeProvenance {
    MergeProvenance::builder()
        .merge(revision('c'))
        .parents(vec![revision('a'), revision('b')])
        .recompute_version(ProducerVersion::new(version).unwrap())
        .build()
}

pub(super) fn record(evidence: MergeEvidence) -> MergeRecord {
    MergeRecord::builder()
        .merge(evidence)
        .provenance(vec![provenance("0.0.21")])
        .bounds(&ResourceBounds::default())
        .build()
        .unwrap()
}

pub(super) fn attempt(
    version_control: &dyn VersionControl,
    revision: &RevisionId,
    bounds: &ResourceBounds,
) -> Result<HistoricalMergeAttempt, HistoricalMergeAttemptError> {
    HistoricalMergeAttempt::builder()
        .version_control(version_control)
        .revision(revision)
        .product_version(&ProducerVersion::new("0.0.21").unwrap())
        .bounds(bounds)
        .evaluate()
}

pub(super) fn history(
    repository: &GraphRepository,
    path: &str,
    versions: [&[u8]; 4],
) -> RevisionId {
    let root = project_commit(repository, &[], &[(path, versions[0])], 1_700_000_000);
    let left = project_commit(
        repository,
        std::slice::from_ref(&root),
        &[(path, versions[1])],
        1_700_000_010,
    );
    let right = project_commit(repository, &[root], &[(path, versions[2])], 1_700_000_020);
    project_commit(
        repository,
        &[left, right],
        &[(path, versions[3])],
        1_700_000_030,
    )
}
