use precision_contract::precision::analysis::v1 as wire;
use precision_contract::precision::annotation::v1::AnalysisRevision;
use serde::de::DeserializeOwned;

use crate::support::{BinaryProject, stderr};

pub(super) fn command_arguments<'a>(
    mode: &'a str,
    operation: &'a str,
    arguments: &'a [String],
) -> Vec<&'a str> {
    let mut all = vec![
        "--mode",
        mode,
        "--output",
        "json",
        "--client",
        "native-surfaces",
        "--author",
        "alice",
        operation,
    ];
    all.extend(arguments.iter().map(String::as_str));
    all
}

pub(super) fn invoke<T: DeserializeOwned>(
    project: &BinaryProject,
    mode: &str,
    operation: &str,
    arguments: &[String],
) -> T {
    serde_json::from_slice(&invoke_bytes(project, mode, operation, arguments)).unwrap()
}

/// The exact CLI response before any parsing, normalization or re-encoding.
pub(super) fn invoke_bytes(
    project: &BinaryProject,
    mode: &str,
    operation: &str,
    arguments: &[String],
) -> Vec<u8> {
    let output = project.run(&command_arguments(mode, operation, arguments));
    assert!(output.status.success(), "{operation}: {}", stderr(&output));
    output.stdout
}

/// The coherent status as a command line user reads it: the summary, then each listing's first page.
#[derive(Debug, PartialEq)]
pub(super) struct StatusView {
    pub(super) summary: wire::GetNativeAnalysisStatusResponse,
    pub(super) selected: Vec<wire::NativeSelectedAnalysis>,
    pub(super) namespaces: Vec<wire::NativeNamespaceSummary>,
    pub(super) invocations: Vec<wire::NativeInvocationObservation>,
}

impl std::ops::Deref for StatusView {
    type Target = wire::GetNativeAnalysisStatusResponse;

    fn deref(&self) -> &Self::Target {
        &self.summary
    }
}

pub(super) fn status(project: &BinaryProject, mode: &str) -> StatusView {
    StatusView {
        summary: invoke(project, mode, "analysis-status", &[]),
        selected: invoke::<wire::ListNativeSelectionsResponse>(
            project,
            mode,
            "list-native-selections",
            &[],
        )
        .selections,
        namespaces: invoke::<wire::ListNativeNamespacesResponse>(
            project,
            mode,
            "list-native-namespaces",
            &[],
        )
        .namespaces,
        invocations: invoke::<wire::ListNativeInvocationsResponse>(
            project,
            mode,
            "list-native-invocations",
            &[],
        )
        .invocations,
    }
}

pub(super) const PRODUCED_MINIMUM_STRING_CHARACTERS: u32 = 4;
pub(super) const SELECTED_MINIMUM_STRING_CHARACTERS: u32 = 5;

pub(super) fn parameter_arguments(input: &str, minimum_string_characters: u32) -> Vec<String> {
    vec![
        "--parameters-input".into(),
        input.into(),
        "--parameters-minimum-string-characters".into(),
        minimum_string_characters.to_string(),
    ]
}

pub(super) fn revision_arguments(revision: &AnalysisRevision) -> Vec<String> {
    vec![
        "--expected-revision-canonical".into(),
        revision.canonical.to_string(),
        "--expected-revision-incarnation".into(),
        revision.incarnation.clone(),
        "--expected-revision-derived".into(),
        revision.derived.to_string(),
        "--expected-revision-view".into(),
        revision.view.clone(),
    ]
}

pub(super) fn assert_publication(result: &wire::NativeAnalysisResult, input: &str) {
    assert_eq!(result.report.input, input);
    assert_ne!(result.report.functions, []);
    precision_fixtures::assert_small_call_graph(&result.report);
    assert!(matches!(
        result.publication.outcome,
        Some(
            wire::native_publication_outcome::Outcome::Stored(_)
                | wire::native_publication_outcome::Outcome::Unchanged(_)
        )
    ));
    assert!(result.cache.outcome.is_some());
    assert!(
        result
            .namespace_id
            .parse::<precision_binary_model::InputIdentity>()
            .is_ok()
    );
}

pub(super) fn assert_recomputed<'a>(
    response: &'a wire::RecomputeSelectedAnalysisResponse,
    input: &str,
    namespace: &str,
) -> &'a wire::NativeAnalysisResult {
    assert!(!response.stop.is_set());
    assert_eq!(response.results.len(), 1);
    let Some(wire::native_recompute_result::Outcome::Published(result)) =
        &response.results[0].outcome
    else {
        panic!("actual native invocation must publish")
    };
    assert_publication(result, input);
    assert_eq!(result.namespace_id, namespace);
    assert_eq!(result.read_revision, response.results[0].observed_revision);
    result
}
