//! A selection belongs to its recipe across two independent builds of the product.

mod certificates;
mod reviews;

use precision_contract::precision::analysis::v1 as wire;
use wire::native_namespace_state::State;
use wire::native_pending_cause::Cause;

use super::support::{
    SELECTED_MINIMUM_STRING_CHARACTERS, StatusView, assert_recomputed, invoke, invoke_bytes,
    parameter_arguments, revision_arguments, status,
};
use crate::support::{BinaryProject, supplied_builds};

#[test]
#[ignore = "requires two independently produced native workspace bundles"]
fn a_different_build_reconstructs_the_selection_without_a_canonical_edit() {
    let directory = tempfile::tempdir().unwrap();
    let [(first, _), (second, _)] = supplied_builds(directory.path());
    let mut project = BinaryProject::with_executable(&first);
    let input = project.load_image(
        "import-thunks.exe",
        &precision_fixtures::import_thunk_image(),
    );
    select(&project, &input, SELECTED_MINIMUM_STRING_CHARACTERS);
    let selection = status(&project, "direct");
    assert_eq!(selection.selected.len(), 1);
    let namespace = &selection.selected[0].namespace_id;
    let head = project.git(&["rev-parse", "HEAD"]);
    let original = reconstruct(&project, &input, namespace);
    let current = assert_current(&project, namespace);
    let witnesses = read_witnesses(&project, namespace);
    assert_checkpoint(&project, &head);

    project.set_executable(&second);
    let reopened = status(&project, "direct");
    assert_eq!(reopened.selected, current.selected);
    assert_eq!(reopened.revision.canonical, current.revision.canonical);
    assert_ne!(reopened.revision.derived, current.revision.derived);
    assert_eq!(reopened.namespaces.len(), 1);
    let row = &reopened.namespaces[0];
    assert_eq!(&row.namespace_id, namespace);
    let Some(State::Pending(pending)) = &row.state.state else {
        panic!("a new build must reconstruct selected output before using it")
    };
    assert!(matches!(
        pending.cause,
        Some(Cause::ReconstructionRequired(true))
    ));
    assert_checkpoint(&project, &head);

    let rebuilt = reconstruct(&project, &input, namespace);
    assert_eq!(rebuilt, original);
    let restored = assert_current(&project, namespace);
    assert_eq!(restored.selected, current.selected);
    assert_eq!(restored.revision.canonical, current.revision.canonical);
    assert_eq!(
        restored.namespaces[0].confirmed_content_digest,
        current.namespaces[0].confirmed_content_digest
    );
    assert_eq!(read_witnesses(&project, namespace), witnesses);
    assert_checkpoint(&project, &head);
}

fn reconstruct(
    project: &BinaryProject,
    input: &str,
    namespace: &str,
) -> wire::AnalyzeStaticResponse {
    let response: wire::RecomputeSelectedAnalysisResponse =
        invoke(project, "direct", "recompute-selected-analysis", &[]);
    let publication = assert_recomputed(&response, input, namespace);
    assert!(matches!(
        publication.publication.outcome,
        Some(wire::native_publication_outcome::Outcome::Stored(_))
    ));
    publication.report.as_option().unwrap().clone()
}

fn assert_current(project: &BinaryProject, namespace: &str) -> StatusView {
    let current = status(project, "direct");
    assert_eq!(current.namespaces.len(), 1);
    let row = &current.namespaces[0];
    assert_eq!(row.namespace_id, namespace);
    assert!(row.confirmed_content_digest.is_some());
    assert!(matches!(row.state.state, Some(State::Current(true))));
    let idle: wire::RecomputeSelectedAnalysisResponse =
        invoke(project, "direct", "recompute-selected-analysis", &[]);
    assert_eq!(idle.results, []);
    assert!(!idle.stop.is_set());
    assert_eq!(status(project, "direct"), current);
    current
}

fn select(project: &BinaryProject, input: &str, minimum: u32) {
    let before: wire::GetNativeAnalysisStatusResponse =
        invoke(project, "direct", "analysis-status", &[]);
    let mut args = parameter_arguments(input, minimum);
    args.extend(revision_arguments(&before.revision));
    let response: wire::SelectNativeAnalysisResponse =
        invoke(project, "direct", "select-native-analysis", &args);
    assert!(response.receipt.is_set());
}

fn reconstruct_owners(project: &BinaryProject, count: usize) -> Vec<String> {
    let rebuilt: wire::RecomputeSelectedAnalysisResponse =
        invoke(project, "direct", "recompute-selected-analysis", &[]);
    assert!(!rebuilt.stop.is_set());
    assert_eq!(rebuilt.results.len(), count);
    let mut namespaces = Vec::new();
    for row in rebuilt.results {
        let Some(wire::native_recompute_result::Outcome::Published(result)) = row.outcome else {
            panic!("each selected owner must publish its reconstruction");
        };
        assert_eq!(row.namespace_id, result.namespace_id);
        namespaces.push(row.namespace_id);
    }
    namespaces.sort();
    namespaces.dedup();
    assert_eq!(namespaces.len(), count);
    namespaces
}

fn evidence_page(
    project: &BinaryProject,
    namespace: &str,
    kind: &str,
) -> (Vec<u8>, wire::ListNativeNamespaceEvidenceResponse) {
    let bytes = invoke_bytes(
        project,
        "direct",
        "list-native-namespace-evidence",
        &[
            "--namespace-id".into(),
            namespace.into(),
            "--kind".into(),
            kind.into(),
        ],
    );
    let response: wire::ListNativeNamespaceEvidenceResponse =
        serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        response.availability.as_known(),
        Some(wire::NativeSourceAvailability::Available)
    );
    assert_eq!(response.next_page_token, "", "the fixture fits one page");
    assert_eq!(response.refusals, []);
    (bytes, response)
}

fn read_witnesses(project: &BinaryProject, namespace: &str) -> [Vec<u8>; 3] {
    ["read", "return-read", "return-query"].map(|kind| {
        let (bytes, response) = evidence_page(project, namespace, kind);
        if kind == "read" {
            assert!(
                !response.rows.is_empty(),
                "every native production enumerates NoReturn facts"
            );
        }
        bytes
    })
}

fn assert_checkpoint(project: &BinaryProject, head: &str) {
    assert_eq!(project.git(&["rev-parse", "HEAD"]), head);
    assert_eq!(
        project.git(&["status", "--porcelain", "--untracked-files=all"]),
        ""
    );
}
