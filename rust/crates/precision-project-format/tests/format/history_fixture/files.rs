use precision_project_format::{EntityFile, ProjectFile, ProjectManifest};
use precision_version_control::RevisionId;

use super::graph_repository::GraphRepository;
use crate::common::{element, numbered_claim};

pub(crate) fn canonical_families() -> Vec<(String, Vec<u8>)> {
    let review = crate::common::conflict_review(
        0x1000,
        "reviewer",
        precision_attribution::TrackingLevel::Complete,
    );
    let conflict =
        precision_project_format::ConflictFile::new(review.conflict().id(), [review]).unwrap();
    let record = crate::common::merge_record(0x1000, vec![]);
    let merge = precision_project_format::MergeReviewFile::new(
        record.identity().unwrap(),
        [crate::common::merge_review(record, "reviewer", None).unwrap()],
    )
    .unwrap();
    vec![
        (crate::common::path_of(0x1000), entity(&[0])),
        (
            ProjectFile::manifest_path(),
            ProjectManifest::builder().build().to_bytes().unwrap(),
        ),
        (
            conflict.path().relative_path(),
            conflict.to_bytes().unwrap(),
        ),
        (merge.path().relative_path(), merge.to_bytes().unwrap()),
    ]
}

pub(crate) fn project_commit(
    repository: &GraphRepository,
    parents: &[RevisionId],
    files: &[(&str, &[u8])],
    seconds: i64,
) -> RevisionId {
    let manifest_path = ProjectFile::manifest_path();
    let manifest = ProjectManifest::builder().build().to_bytes().unwrap();
    let mut complete = files.to_vec();
    if !files.iter().any(|(path, _)| *path == manifest_path) {
        complete.push((&manifest_path, &manifest));
    }
    repository.commit(parents, &complete, seconds)
}

pub(crate) fn entity(ordinals: &[u8]) -> Vec<u8> {
    entity_at(0x1000, ordinals)
}

pub(crate) fn entity_at(address: u64, ordinals: &[u8]) -> Vec<u8> {
    let file = EntityFile::builder()
        .element(element(address))
        .claims(
            ordinals
                .iter()
                .map(|ordinal| numbered_claim(address, usize::from(*ordinal))),
        )
        .build()
        .unwrap();
    file.to_bytes().unwrap()
}

pub(crate) fn merge_above(
    repository: &GraphRepository,
    bases: &[RevisionId],
    files: &[(&str, &[u8])],
    seconds: i64,
) -> RevisionId {
    let left = repository.commit(bases, files, seconds);
    let mut reversed = bases.to_vec();
    reversed.reverse();
    let right = repository.commit(&reversed, files, seconds + 1);
    repository.commit(&[left, right], files, seconds + 2)
}
