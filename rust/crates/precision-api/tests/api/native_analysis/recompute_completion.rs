use super::support::{SERVICE, check_status, client, loaded_with_config, status};
use crate::support::{human, survives};
use precision_api::RawCall;
use precision_contract::precision::analysis::v1 as wire;
use precision_journal::NamespaceState;
use precision_operations::OperationsConfig;
use precision_resource_bounds::ResourceBounds;

/// Pass memory under which the second of the two selected publications is refused.
pub(super) const LOW_MEMORY: u64 = 250_000;

/// Times the measured need of one publication that two publications may at most cost.
///
/// Two publications need twice as much, and the doubling that finds their bound may land twice above that.
const BOTH_PUBLICATIONS_CEILING: u64 = 4;

/// The part of the measured need within which the search for it stops.
const NEED_PRECISION: u64 = 16;

fn native_input_variant(suffix: u8) -> Vec<u8> {
    let mut bytes = precision_fixtures::import_thunk_image();
    bytes.push(suffix);
    bytes
}

/// Runs just the first input in a separate project, with no later invocation that can fail.
async fn independent_publication(path: &std::path::Path) -> (wire::AnalyzeStaticResponse, usize) {
    use crate::support::{Harness, counted_attested_native_parts};
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    let who = human("native-completion", "alice");
    let reference_calls = Arc::new(AtomicUsize::new(0));
    let reference = Harness::with_parts(
        OperationsConfig::builder().build(),
        counted_attested_native_parts(Arc::clone(&reference_calls)),
    );
    let reference_path = reference.directory.root().join("native-reference.exe");
    std::fs::copy(path, &reference_path).unwrap();
    let operations = reference.api.operations();
    let input = operations
        .load_input(&reference_path, &who)
        .unwrap()
        .continue_value()
        .expect("test operation completed")
        .image()
        .identity();
    let before = crate::support::status_of(operations);
    operations
        .select_native_analysis(input, &[], 4, before.revision, &who)
        .unwrap()
        .continue_value()
        .expect("test operation completed");
    let reference_response = client(&reference, &who)
        .recompute_selected_analysis_with_response_budget(
            wire::RecomputeSelectedAnalysisRequest::default(),
        )
        .await
        .unwrap()
        .into_owned();
    assert_eq!(reference_response.results.len(), 1);
    assert!(!reference_response.stop.is_set());
    let Some(wire::native_recompute_result::Outcome::Published(reference_publication)) =
        &reference_response.results[0].outcome
    else {
        panic!("the independent A-only reference must publish")
    };
    let original_report = reference_publication.report.as_option().unwrap().clone();
    let expected_calls = reference_calls.load(Ordering::SeqCst);
    assert!(expected_calls > 0);
    (original_report, expected_calls)
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
async fn a_reloaded_missing_input_keeps_the_earlier_complete_publication() {
    use crate::support::{Harness, counted_attested_native_parts};
    use precision_operations::InvocationState;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    let who = human("native-completion", "alice");
    for record_capacity in [8192, 4096] {
        for json in [false, true] {
            let calls = Arc::new(AtomicUsize::new(0));
            let harness = Harness::with_parts(
                OperationsConfig::builder().build(),
                counted_attested_native_parts(Arc::clone(&calls)),
            );
            let mut directory = std::fs::canonicalize(harness.directory.root()).unwrap();
            for _ in 0..50 {
                directory.push("reachable-input-component".repeat(4));
            }
            std::fs::create_dir_all(&directory).unwrap();
            let mut selected_inputs = Vec::new();
            for suffix in [0_u8, 1] {
                let path = directory.join(format!("native-{suffix}.exe"));
                std::fs::write(&path, native_input_variant(suffix)).unwrap();
                let operations = harness.api.operations();
                let input = operations
                    .load_input(&path, &who)
                    .unwrap()
                    .continue_value()
                    .expect("test operation completed")
                    .image()
                    .identity();
                let before = crate::support::status_of(operations);
                operations
                    .select_native_analysis(input, &[], 4, before.revision, &who)
                    .unwrap()
                    .continue_value()
                    .expect("test operation completed");
                let after = crate::support::status_of(operations);
                let namespace = after
                    .selected
                    .iter()
                    .find(|held| held.request.input == input)
                    .unwrap()
                    .namespace;
                selected_inputs.push((namespace, input, path));
            }
            selected_inputs.sort_by_key(|held| held.0);
            // The namespace includes the recipe. A change to its limits can reorder the two inputs.
            let (original_report, expected_calls) =
                independent_publication(&selected_inputs[0].2).await;
            let unavailable_namespace = selected_inputs[1].0;
            for suffix in 2_u8..=u8::MAX {
                let path = directory.join(format!("native-independent-{suffix}.exe"));
                std::fs::write(&path, native_input_variant(suffix)).unwrap();
                let operations = harness.api.operations();
                let input = operations
                    .load_input(&path, &who)
                    .unwrap()
                    .continue_value()
                    .expect("test operation completed")
                    .image()
                    .identity();
                let namespace = operations
                    .native_recipe(input, &[], 4)
                    .unwrap()
                    .continue_value()
                    .expect("test operation completed")
                    .namespace()
                    .unwrap();
                if namespace > unavailable_namespace {
                    let before = crate::support::status_of(operations);
                    operations
                        .select_native_analysis(input, &[], 4, before.revision, &who)
                        .unwrap()
                        .continue_value()
                        .expect("test operation completed");
                    selected_inputs.push((namespace, input, path));
                    break;
                }
            }
            assert_eq!(selected_inputs.len(), 3);
            let harness = harness.reopened_with_parts(
                OperationsConfig::builder()
                    .bounds(
                        ResourceBounds::builder()
                            .project_record_size_bytes(record_capacity)
                            .build(),
                    )
                    .build(),
                counted_attested_native_parts(Arc::clone(&calls)),
            );
            harness
                .api
                .operations()
                .image(selected_inputs[0].1)
                .unwrap()
                .continue_value()
                .expect("test operation completed");
            std::fs::remove_file(&selected_inputs[1].2).unwrap();
            assert_eq!(calls.load(Ordering::SeqCst), 0);
            let before = crate::support::status_of(harness.api.operations());
            let response = if json {
                RawCall::send(
                    &harness.transport,
                    &who,
                    &format!("{SERVICE}/RecomputeSelectedAnalysisWithResponseBudget"),
                    "{}",
                )
                .await
                .map(|raw| {
                    serde_json::from_str::<wire::RecomputeSelectedAnalysisResponse>(&raw).unwrap()
                })
                .map_err(|error| format!("{error:?}"))
            } else {
                client(&harness, &who)
                    .recompute_selected_analysis_with_response_budget(
                        wire::RecomputeSelectedAnalysisRequest::default(),
                    )
                    .await
                    .map(connectrpc::client::UnaryResponse::into_owned)
                    .map_err(|error| format!("{error:?}"))
            };
            let after = crate::support::status_of(harness.api.operations());
            assert_eq!(after.revision.canonical, before.revision.canonical);
            assert_eq!(after.selected, before.selected);
            let actual_calls = calls.load(Ordering::SeqCst);
            assert_eq!(
                actual_calls,
                if record_capacity == 8192 {
                    expected_calls * 2
                } else {
                    expected_calls
                }
            );
            assert!(
                after
                    .invocations
                    .iter()
                    .any(|held| held.namespace == selected_inputs[0].0
                        && matches!(held.state, InvocationState::Completed { .. }))
            );
            if record_capacity == 8192 {
                assert!(
                    after
                        .invocations
                        .iter()
                        .any(|held| held.namespace == selected_inputs[1].0
                            && matches!(held.state, InvocationState::Refused { .. }))
                );
                assert!(
                    after
                        .invocations
                        .iter()
                        .any(|held| held.namespace == selected_inputs[2].0
                            && matches!(held.state, InvocationState::Completed { .. }))
                );
            } else {
                assert!(
                    !after
                        .invocations
                        .iter()
                        .any(|held| held.namespace == selected_inputs[1].0)
                );
                assert!(!after.catalog.namespaces.contains_key(&selected_inputs[1].0));
                assert!(
                    !after
                        .invocations
                        .iter()
                        .any(|held| held.namespace == selected_inputs[2].0)
                );
                assert!(!after.catalog.namespaces.contains_key(&selected_inputs[2].0));
            }
            let response = response.unwrap();
            if record_capacity == 8192 {
                assert!(!response.stop.is_set());
                assert_eq!(response.results.len(), 3);
            } else {
                assert_eq!(response.results.len(), 1);
                assert_eq!(response.stop.code, "resource_exhausted");
                assert!(response.stop.message.contains("project-record-size"));
                assert!(response.stop.message.contains("limit is 4096 bytes"));
            }
            let first = &response.results[0];
            let Some(wire::native_recompute_result::Outcome::Published(published)) = &first.outcome
            else {
                panic!("the earlier complete publication must remain in the response")
            };
            assert_eq!(
                published.namespace_id,
                selected_inputs[0].0.identity().to_string()
            );
            assert_eq!(published.read_revision, first.observed_revision);
            assert_eq!(
                published.read_revision.derived,
                before.revision.derived.get()
            );
            assert_eq!(published.report.as_option(), Some(&original_report));
            assert!(
                matches!(published.publication.outcome, Some(wire::native_publication_outcome::Outcome::Stored(ref revision)) if revision.derived == before.revision.derived.get() + 1)
            );
            assert!(
                matches!(published.cache.outcome, Some(wire::native_report_cache_outcome::Outcome::Published(ref cache)) if matches!(cache.outcome.outcome, Some(wire::native_cache_write_outcome::Outcome::Stored(true))))
            );
            if record_capacity == 8192 {
                let Some(wire::native_recompute_result::Outcome::Refused(refusal)) =
                    &response.results[1].outcome
                else {
                    panic!("the admitted missing input must retain its original full refusal")
                };
                let invocation = after
                    .invocations
                    .iter()
                    .find(|held| held.namespace == selected_inputs[1].0)
                    .unwrap();
                let InvocationState::Refused { cause } = &invocation.state else {
                    panic!("a case this test does not drive")
                };
                let precision_operations::OperationError::InputUnreadable { source, .. } =
                    cause.as_ref()
                else {
                    panic!("the actual persisted missing path must be the original cause")
                };
                assert_eq!(source.kind(), std::io::ErrorKind::NotFound);
                assert_eq!(refusal.code, "not_found");
                assert_eq!(refusal.message, format!("{cause}: {source}"));
                assert!(refusal.message.len() > 4096);
                let Some(wire::native_recompute_result::Outcome::Published(later)) =
                    &response.results[2].outcome
                else {
                    panic!(
                        "the later independent fitting candidate must complete after the item refusal"
                    )
                };
                assert_eq!(
                    later.namespace_id,
                    selected_inputs[2].0.identity().to_string()
                );
                assert_eq!(later.read_revision, response.results[2].observed_revision);
                assert!(later.report.is_set());
                assert!(
                    matches!(later.publication.outcome, Some(wire::native_publication_outcome::Outcome::Stored(ref revision)) if revision.derived == after.revision.derived.get())
                );
            }
        }
    }
}

pub(super) async fn selected_completion_fixture(memory: u64) -> crate::support::Harness {
    selected_completion_fixture_with_parts(memory, crate::support::attested_native_parts()).await
}

pub(super) async fn selected_completion_fixture_with_parts(
    memory: u64,
    parts: precision_operations::AnalysisParts,
) -> crate::support::Harness {
    selected_completion_fixture_with_minima(memory, parts, &[4, 5]).await
}

pub(super) async fn selected_completion_fixture_with_minima(
    memory: u64,
    parts: precision_operations::AnalysisParts,
    minimums: &[u32],
) -> crate::support::Harness {
    try_selected_completion_fixture(memory, parts, minimums)
        .await
        .unwrap()
}

/// The fixture with its selections, or the refusal of the first selection `memory` does not admit.
async fn try_selected_completion_fixture(
    memory: u64,
    parts: precision_operations::AnalysisParts,
    minimums: &[u32],
) -> Result<crate::support::Harness, connectrpc::ConnectError> {
    let config = OperationsConfig::builder()
        .bounds(
            ResourceBounds::builder()
                .project_record_size_bytes(65536)
                .pass_memory_bytes(memory)
                .build(),
        )
        .build();
    let (harness, mut parameters) = super::support::loaded_with_parts_on(
        config,
        parts,
        std::sync::Arc::new(precision_clock::SystemClock),
    );
    let who = human("native-batch", "alice");
    for &minimum in minimums {
        parameters.minimum_string_characters = Some(minimum);
        let before = status(&harness).await;
        client(&harness, &who)
            .select_native_analysis(wire::SelectNativeAnalysisRequest {
                parameters: parameters.clone().into(),
                expected_revision: before.revision.clone(),
                ..Default::default()
            })
            .await?;
    }
    Ok(harness)
}

/// Publications of the two selections a recompute completes under `memory` bytes of pass memory.
async fn publications_under(memory: u64, json: bool) -> usize {
    let selected =
        try_selected_completion_fixture(memory, crate::support::attested_native_parts(), &[4, 5])
            .await;
    let Ok(harness) = selected else {
        return 0;
    };
    let who = human("native-batch", "alice");
    super::support::recomputed(&harness, &who, json)
        .await
        .results
        .iter()
        .filter(|item| {
            matches!(
                item.outcome,
                Some(wire::native_recompute_result::Outcome::Published(_))
            )
        })
        .count()
}

/// Smallest pass memory that admits one publication, to within one part in `NEED_PRECISION`.
async fn memory_for_one_publication(json: bool) -> u64 {
    assert!(publications_under(LOW_MEMORY, json).await >= 1);
    let (mut refused, mut admitted) = (0, LOW_MEMORY);
    while admitted - refused > admitted / NEED_PRECISION {
        let memory = refused + (admitted - refused) / 2;
        if publications_under(memory, json).await >= 1 {
            admitted = memory;
        } else {
            refused = memory;
        }
    }
    admitted
}

/// A pass memory that admits both publications: the first doubling of the low bound that does.
///
/// Found by the test, since what a publication needs follows the size of the contract's response types.
/// It stays within `BOTH_PUBLICATIONS_CEILING` times the measured need of one publication.
pub(super) async fn memory_for_both_publications(json: bool) -> u64 {
    let one = memory_for_one_publication(json).await;
    let ceiling = one * BOTH_PUBLICATIONS_CEILING;
    let mut memory = LOW_MEMORY;
    while publications_under(memory, json).await < 2 {
        memory = memory.checked_mul(2).expect("a pass memory admits both");
        assert!(
            memory <= ceiling,
            "one publication needs {one} bytes and two need more than {ceiling}"
        );
    }
    eprintln!("json={json}: one publication needs {one} bytes, both pass under {memory}");
    assert!(memory <= ceiling, "{memory} bytes exceed {ceiling}");
    memory
}

/// The batch stop of a recompute whose second item the low bound refused.
///
/// Whether the batch stops after that item follows the bytes the bound has left, which follow the sizes of the
/// encoded answer: a JSON answer carries the stop or not, and one it carries names the bound.
pub(super) fn assert_low_memory_stop(
    response: &wire::RecomputeSelectedAnalysisResponse,
    json: bool,
) {
    if !json {
        assert!(response.stop.is_set());
    }
    if let Some(stop) = response.stop.as_option() {
        assert_eq!(stop.code, "resource_exhausted");
        assert!(stop.message.contains("pass-memory"));
        assert!(stop.message.contains("limit is 250000 bytes"));
    }
}

async fn check_memory_completion_controls(cases: &[(u64, usize)]) {
    check_memory_completion_controls_for_codecs(cases, &[false, true]).await;
}

#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
async fn check_memory_completion_controls_for_codecs(cases: &[(u64, usize)], codecs: &[bool]) {
    for &(memory, expected_publications) in cases {
        for &json in codecs {
            let harness = selected_completion_fixture(memory).await;
            let who = human("native-batch", "alice");
            let before = crate::support::status_of(harness.api.operations());
            let response = super::support::recomputed(&harness, &who, json).await;
            survives(&response);
            eprintln!(
                "completion codec_json={json} stop={:?} outcomes={:?}",
                response.stop,
                response
                    .results
                    .iter()
                    .map(|item| (
                        &item.namespace_id,
                        match &item.outcome {
                            Some(wire::native_recompute_result::Outcome::Published(_)) =>
                                "published",
                            Some(wire::native_recompute_result::Outcome::Refused(_)) => "refused",
                            None => "missing",
                        }
                    ))
                    .collect::<Vec<_>>()
            );
            for item in &response.results {
                if let Some(wire::native_recompute_result::Outcome::Refused(refusal)) =
                    &item.outcome
                {
                    eprintln!(
                        "completion actual refusal memory={memory} json={json} namespace={} code={} message={}",
                        item.namespace_id, refusal.code, refusal.message
                    );
                }
            }
            assert_eq!(response.results.len(), 2);
            if memory == LOW_MEMORY {
                assert_low_memory_stop(&response, json);
            } else {
                assert!(!response.stop.is_set());
            }
            let mut publications = 0;
            for (index, held) in response.results.iter().enumerate() {
                match &held.outcome {
                    Some(wire::native_recompute_result::Outcome::Published(produced)) => {
                        publications += 1;
                        assert_eq!(produced.namespace_id, held.namespace_id);
                        assert_eq!(produced.read_revision, held.observed_revision);
                        assert!(produced.publication.is_set());
                        assert!(produced.cache.is_set());
                        assert!(produced.report.is_set());
                    }
                    Some(wire::native_recompute_result::Outcome::Refused(refusal)) => {
                        assert_eq!(memory, LOW_MEMORY);
                        assert_eq!(index, 1);
                        assert_eq!(refusal.code, "resource_exhausted");
                        assert!(refusal.message.contains("pass-memory"));
                        assert!(refusal.message.contains("limit is 250000 bytes"));
                    }
                    None => panic!("every admitted result must retain its complete outcome"),
                }
            }
            assert_eq!(publications, expected_publications);
            let after = crate::support::status_of(harness.api.operations());
            assert_eq!(after.selected, before.selected);
            assert_eq!(after.revision.canonical, before.revision.canonical);
            assert_eq!(after.invocations.len(), response.results.len());
            check_status(&after, &status(&harness).await);
            for invocation in &after.invocations {
                let held = response
                    .results
                    .iter()
                    .find(|held| held.namespace_id == invocation.namespace.identity().to_string())
                    .unwrap();
                assert_eq!(
                    invocation.revision.canonical.get(),
                    held.observed_revision.canonical
                );
                assert_eq!(
                    invocation.revision.derived.get(),
                    held.observed_revision.derived
                );
                assert_eq!(
                    invocation.revision.incarnation.to_string(),
                    held.observed_revision.incarnation
                );
                assert_eq!(
                    invocation.revision.view.to_string(),
                    held.observed_revision.view
                );
                match (&invocation.state, &held.outcome) {
                    (
                        precision_operations::InvocationState::Completed { .. },
                        Some(wire::native_recompute_result::Outcome::Published(_)),
                    ) => {}
                    (
                        precision_operations::InvocationState::Refused { cause },
                        Some(wire::native_recompute_result::Outcome::Refused(refusal)),
                    ) => {
                        super::support::assert_original_memory_refusal(cause, refusal, LOW_MEMORY);
                    }
                    _ => panic!("the invocation and admitted outcome must agree"),
                }
            }
            assert_eq!(
                after
                    .catalog
                    .namespaces
                    .values()
                    .filter(|held| *held.state() == NamespaceState::Current)
                    .count(),
                expected_publications
            );
        }
    }
}

#[tokio::test]
async fn actual_memory_completion_preserves_admitted_outcomes_in_both_connect_codecs() {
    let both = memory_for_both_publications(false)
        .await
        .max(memory_for_both_publications(true).await);
    check_memory_completion_controls(&[(LOW_MEMORY, 1), (both, 2)]).await;
}

#[tokio::test]
async fn original_low_memory_completion_control_in_protobuf() {
    check_memory_completion_controls_for_codecs(&[(LOW_MEMORY, 1)], &[false]).await;
}

#[tokio::test]
async fn original_low_memory_completion_control_in_json() {
    check_memory_completion_controls_for_codecs(&[(LOW_MEMORY, 1)], &[true]).await;
}

#[tokio::test]
async fn original_raised_memory_admits_complete_publications_in_protobuf() {
    let memory = memory_for_both_publications(false).await;
    check_memory_completion_controls_for_codecs(&[(memory, 2)], &[false]).await;
}

#[tokio::test]
async fn original_raised_memory_admits_complete_publications_in_json() {
    let memory = memory_for_both_publications(true).await;
    check_memory_completion_controls_for_codecs(&[(memory, 2)], &[true]).await;
}

#[tokio::test]
async fn configured_default_memory_admits_the_complete_publications_in_both_connect_codecs() {
    let memory =
        ResourceBounds::default().limit(precision_resource_bounds::ResourceBound::PassMemory);
    assert!(memory > 350_000);
    eprintln!("existing default PassMemory positive control: {memory} bytes");
    check_memory_completion_controls(&[(memory, 2)]).await;
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
async fn persisted_unavailable_selection_keeps_its_refusal_and_an_independent_success() {
    use precision_binary_model::InputIdentity;
    use precision_claims::{
        AnalysisRequest, NamespaceId, Producer, ProducerName, ProducerVersion, SelectedAnalysis,
        SelectedAnalysisSet,
    };
    use precision_journal::ManifestEdit;
    for json in [false, true] {
        let (harness, parameters) = loaded_with_config(OperationsConfig::builder().build());
        let who = human("native-batch", "alice");
        let operations = harness.api.operations();
        for minimum in [4, 5] {
            let before = crate::support::status_of(operations);
            operations
                .select_native_analysis(
                    parameters.input.parse().unwrap(),
                    &[],
                    minimum,
                    before.revision,
                    &who,
                )
                .unwrap()
                .continue_value()
                .expect("test operation completed");
        }
        let selected = crate::support::status_of(operations);
        let unavailable = NamespaceId::new(
            "0000000000000000000000000000000000000000000000000000000000000000"
                .parse::<InputIdentity>()
                .unwrap(),
        );
        let mut selections = selected.selected.clone();
        selections.push(
            SelectedAnalysis::builder()
                .namespace(unavailable)
                .request(
                    AnalysisRequest::builder()
                        .input(parameters.input.parse().unwrap())
                        .producer(
                            Producer::builder()
                                .name(ProducerName::new("unregistered-native-api-factory").unwrap())
                                .version(ProducerVersion::new("fixture-version").unwrap())
                                .build(),
                        )
                        .additional_entries(Vec::new())
                        .minimum_string_characters(4)
                        .build(),
                )
                .selected_by(operations.tracking_level().project(&who))
                .build(),
        );
        operations
            .project()
            .commit_changes_on_view(
                operations.tracking_level().project(&who),
                Vec::new(),
                vec![ManifestEdit::set_selected_analysis(
                    SelectedAnalysisSet::new(selections).unwrap(),
                )],
                Vec::new(),
                Some(selected.revision),
            )
            .unwrap()
            .continue_value()
            .expect("test operation completed");
        let before = crate::support::status_of(operations);
        assert_eq!(before.selected.first().unwrap().namespace, unavailable);
        let response = if json {
            let raw = RawCall::send(
                &harness.transport,
                &who,
                &format!("{SERVICE}/RecomputeSelectedAnalysisWithResponseBudget"),
                "{}",
            )
            .await
            .unwrap();
            serde_json::from_str::<wire::RecomputeSelectedAnalysisResponse>(&raw).unwrap()
        } else {
            client(&harness, &who)
                .recompute_selected_analysis_with_response_budget(
                    wire::RecomputeSelectedAnalysisRequest::default(),
                )
                .await
                .unwrap()
                .into_owned()
        };
        survives(&response);
        assert!(!response.stop.is_set());
        assert_eq!(response.results.len(), 3);
        assert_eq!(
            response.results[0].namespace_id,
            unavailable.identity().to_string()
        );
        let refused = response
            .results
            .iter()
            .find(|held| held.namespace_id == unavailable.identity().to_string())
            .unwrap();
        let Some(wire::native_recompute_result::Outcome::Refused(cause)) = &refused.outcome else {
            panic!("the unavailable original factory must retain its per-item refusal")
        };
        assert_eq!(cause.code, "failed_precondition");
        assert!(cause.message.contains("unavailable"));
        let successful = response
            .results
            .iter()
            .filter(|held| {
                matches!(
                    held.outcome,
                    Some(wire::native_recompute_result::Outcome::Published(_))
                )
            })
            .count();
        assert_eq!(successful, 2);
        for held in response.results.iter().skip(1) {
            let Some(wire::native_recompute_result::Outcome::Published(produced)) = &held.outcome
            else {
                panic!("every later independent success must retain its original projection")
            };
            assert_eq!(produced.namespace_id, held.namespace_id);
            assert_eq!(produced.read_revision, held.observed_revision);
            assert_eq!(produced.report.input, parameters.input);
            assert_ne!(produced.report.functions.len(), 0);
            assert!(produced.publication.is_set());
            assert!(produced.cache.is_set());
            assert_eq!(
                held.observed_revision.canonical,
                before.revision.canonical.get()
            );
            assert_eq!(
                held.observed_revision.incarnation,
                before.revision.incarnation.to_string()
            );
        }
        let after = crate::support::status_of(operations);
        assert_eq!(after.selected, before.selected);
        assert_eq!(after.revision.canonical, before.revision.canonical);
        assert_eq!(after.invocations.len(), 3);
        assert_eq!(
            after.revision.derived.get(),
            before.revision.derived.get() + 2
        );
        check_status(&after, &status(&harness).await);
    }
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
async fn zero_response_capacity_refuses_before_the_first_actual_invocation() {
    use bytes::Bytes;
    use connectrpc::client::{ClientTransport, full_body};
    use http::{Request, StatusCode, header};
    use http_body_util::BodyExt;
    for capacity in [0, 1] {
        for json in [false, true] {
            let config = OperationsConfig::builder()
                .bounds(
                    ResourceBounds::builder()
                        .api_response_size_bytes(capacity)
                        .build(),
                )
                .build();
            let (harness, parameters) = loaded_with_config(config);
            let who = human("native-response-cap", "alice");
            let operations = harness.api.operations();
            let before_selection = crate::support::status_of(operations);
            operations
                .select_native_analysis(
                    parameters.input.parse().unwrap(),
                    &[],
                    4,
                    before_selection.revision,
                    &who,
                )
                .unwrap()
                .continue_value()
                .expect("test operation completed");
            let before = crate::support::status_of(operations);
            let path = format!("{SERVICE}/RecomputeSelectedAnalysisWithResponseBudget");
            let mut request = Request::post(&path).header(
                header::CONTENT_TYPE,
                if json {
                    "application/json"
                } else {
                    "application/proto"
                },
            );
            for (name, value) in precision_api::AttributionHeaders::write(&who).unwrap() {
                request = request.header(name, value);
            }
            let response = harness
                .transport
                .send(
                    request
                        .body(full_body(if json {
                            Bytes::from_static(b"{}")
                        } else {
                            Bytes::new()
                        }))
                        .unwrap(),
                )
                .await
                .unwrap();
            let after = crate::support::status_of(operations);
            eprintln!(
                "capacity={capacity} json={json} before revision={:?} namespaces={} attestations={} owners={} invocations={} after revision={:?} namespaces={} attestations={} owners={} invocations={}",
                before.revision,
                before.catalog.namespaces.len(),
                before.attestations.len(),
                before.owners.len(),
                before.invocations.len(),
                after.revision,
                after.catalog.namespaces.len(),
                after.attestations.len(),
                after.owners.len(),
                after.invocations.len()
            );
            assert_eq!(after.revision, before.revision);
            assert_eq!(after.selected, before.selected);
            assert_eq!(after.catalog, before.catalog);
            assert_eq!(after.attestations, before.attestations);
            assert_eq!(after.owners, before.owners);
            assert_eq!(before.invocations.len(), 0);
            assert_eq!(after.invocations.len(), 0);
            assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
            assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
            assert_eq!(response.headers()[header::CONTENT_LENGTH], "0");
            assert!(response.headers().get(header::CONTENT_ENCODING).is_none());
            assert_eq!(
                response
                    .into_body()
                    .collect()
                    .await
                    .unwrap()
                    .to_bytes()
                    .len(),
                0
            );
            if json {
                let refusal = RawCall::send(&harness.transport, &who, &path, "{}")
                    .await
                    .unwrap_err();
                assert!(matches!(
                    &refusal,
                    precision_api::CallFailure::Remote {
                        status: StatusCode::TOO_MANY_REQUESTS,
                        ..
                    }
                ));
                assert_eq!(refusal.code(), "unavailable");
                assert_eq!(refusal.message(), None);
            } else {
                let refusal = client(&harness, &who)
                    .recompute_selected_analysis_with_response_budget(
                        wire::RecomputeSelectedAnalysisRequest::default(),
                    )
                    .await
                    .expect_err(
                        "an unadmitted complete response must refuse before native effects",
                    );
                assert_eq!(refusal.code, connectrpc::ErrorCode::Unavailable);
            }
            let final_state = crate::support::status_of(operations);
            assert_eq!(final_state.revision, before.revision);
            assert_eq!(final_state.catalog, before.catalog);
            assert_eq!(final_state.selected, before.selected);
            assert_eq!(final_state.attestations, before.attestations);
            assert_eq!(final_state.owners, before.owners);
            assert_eq!(final_state.invocations.len(), 0);
        }
    }
}

#[tokio::test]
async fn low_response_capacity_bounds_errors_before_native_dispatch() {
    low_response_capacity_bounds_early_error(false).await;
}

#[tokio::test]
async fn low_response_capacity_bounds_invalid_unary_payload_before_native_dispatch() {
    low_response_capacity_bounds_early_error(true).await;
}

async fn low_response_capacity_bounds_early_error(malformed_payload: bool) {
    use bytes::Bytes;
    use connectrpc::client::{ClientTransport, full_body};
    use http::{Request, StatusCode, header};
    use http_body_util::BodyExt;
    for capacity in [0, 1] {
        for json in [false, true] {
            let config = OperationsConfig::builder()
                .bounds(
                    ResourceBounds::builder()
                        .api_response_size_bytes(capacity)
                        .build(),
                )
                .build();
            let (harness, _) = loaded_with_config(config);
            let who = human("native-response-parse", "alice");
            let before = crate::support::status_of(harness.api.operations());
            let mut request = Request::post(format!(
                "{SERVICE}/RecomputeSelectedAnalysisWithResponseBudget"
            ))
            .header(
                header::CONTENT_TYPE,
                if json {
                    "application/json"
                } else {
                    "application/proto"
                },
            );
            for (name, value) in precision_api::AttributionHeaders::write(&who).unwrap() {
                request = request.header(name, value);
            }
            if !malformed_payload {
                request = request.header("precision-decision-origin", "invalid-origin");
            }
            let payload = match (json, malformed_payload) {
                (true, true) => Bytes::from_static(b"{"),
                (false, true) => Bytes::from_static(b"\x80"),
                (true, false) => Bytes::from_static(b"{}"),
                (false, false) => Bytes::new(),
            };
            let response = harness
                .transport
                .send(request.body(full_body(payload)).unwrap())
                .await
                .unwrap();
            let after = crate::support::status_of(harness.api.operations());
            assert_eq!(after.revision, before.revision);
            assert_eq!(after.selected, before.selected);
            assert_eq!(after.catalog, before.catalog);
            assert_eq!(after.attestations, before.attestations);
            assert_eq!(after.owners, before.owners);
            assert_eq!(after.invocations.len(), 0);
            let status = response.status();
            let body = response.into_body().collect().await.unwrap().to_bytes();
            eprintln!(
                "capacity={capacity} json={json} malformed_payload={malformed_payload} status={status} body={body:?}"
            );
            assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
            assert_eq!(body.len(), 0);
        }
    }
}
