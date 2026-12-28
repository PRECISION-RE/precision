use std::ops::ControlFlow;

use precision_binary_model::InputIdentity;
use precision_project_format::{
    ManifestMergeEvaluation, MergeProvenance, MergeRecord, ProjectManifest,
};
use precision_resource_bounds::ResourceBounds;
use precision_version_control::{ProjectTreeWalk, RevisionId};

pub(super) fn root(digit: char) -> RevisionId {
    RevisionId::new(digit.to_string().repeat(40)).unwrap()
}

pub(super) fn walk(digit: Option<char>) -> ProjectTreeWalk {
    ProjectTreeWalk::builder()
        .maybe_root(digit.map(root))
        .completion(ControlFlow::Continue(()))
        .build()
}

pub(super) fn lost_inputs(origin: &MergeProvenance) -> Vec<MergeRecord> {
    let first = ProjectManifest::builder().build();
    let second = ProjectManifest::builder()
        .inputs(vec![
            InputIdentity::of_content(b"first lost input"),
            InputIdentity::of_content(b"second lost input"),
        ])
        .build();
    let bounds = ResourceBounds::default();
    let remaining: Vec<_> = std::iter::once(&second)
        .chain(std::iter::repeat_n(&first, origin.parents().len() - 2))
        .collect();
    ManifestMergeEvaluation::evaluate(Some(&first), &first, &remaining, &first, &bounds)
        .unwrap()
        .findings(origin, &bounds)
        .unwrap()
}
