mod catalog_loss;
mod client_budget;
mod invocation_binding;
mod legacy_peer;
mod listing;
mod listing_fit;
mod listing_wire_fit;
mod original_memory_control;
mod recompute_completion;
mod recompute_response_capacity;
mod record_bound;
mod response_budget;
mod selection_binding;
mod source_roles;
mod support;

use crate::support::{attested_native_parts, human, llm, survives};
use connectrpc::ErrorCode;
use precision_api::RawCall;
use precision_clock::{Clock, ManualClock};
use precision_contract::precision::analysis::v1 as wire;
use precision_operations::OperationsConfig;
use std::sync::Arc;
use support::{SERVICE, check_status, client, loaded, status};

#[tokio::test]
async fn resource_and_late_projection_refusals_precede_every_native_publication() {
    use precision_store::{Store, StoreRead};
    for expired in [false, true] {
        let config = OperationsConfig::builder()
            .bounds(
                precision_resource_bounds::ResourceBounds::builder()
                    .pass_time_budget_ms(500)
                    .build(),
            )
            .build();
        let time_budget = config.bounds().pass_time_budget();
        let whole_limit = usize::try_from(
            config
                .bounds()
                .limit(precision_resource_bounds::ResourceBound::PassMemory),
        )
        .unwrap();
        let clock = Arc::new(ManualClock::new());
        let (harness, parameters) =
            support::loaded_with_clock(config, Arc::clone(&clock) as Arc<dyn Clock>);
        let operations = harness.api.operations();
        let before = crate::support::status_of(operations);
        let invoked = std::cell::Cell::new(false);
        let error = operations
            .produce_native_with(
                parameters.input.parse().unwrap(),
                &[],
                4,
                |prepared, budget| {
                    invoked.set(true);
                    assert_eq!(prepared.read_revision, before.revision);
                    assert_ne!(prepared.report.functions.len(), 0);
                    assert_eq!(
                        crate::support::status_of(operations).revision,
                        before.revision
                    );
                    if expired {
                        clock.advance(time_budget);
                    } else {
                        budget
                            .charge_payload(whole_limit)
                            .map_err(precision_operations::NativeProducerError::from)?;
                    }
                    Ok(std::ops::ControlFlow::Continue(()))
                },
            )
            .unwrap_err();
        assert!(invoked.get());
        assert_eq!(
            precision_api::ErrorCodes::of(error).code,
            if expired {
                ErrorCode::DeadlineExceeded
            } else {
                ErrorCode::ResourceExhausted
            }
        );
        let after = crate::support::status_of(operations);
        assert_eq!(after.revision, before.revision);
        assert_eq!(after.catalog, before.catalog);
        assert_eq!(after.selected, before.selected);
        let directory = harness.into_directory();
        let path = directory
            .root()
            .join(precision_project::constants::LOCAL_STATE_DIRECTORY)
            .join(precision_project::constants::STORE_FILE_NAME);
        let store = precision_store_redb::RedbStore::open(&path).unwrap();
        assert_eq!(
            store
                .read()
                .unwrap()
                .scan_from(precision_journal::constants::CACHE_RESULTS_TABLE, &[], 1,)
                .unwrap(),
            Vec::<precision_store::KeyValue>::new()
        );
        drop(store);
        let healthy = crate::support::Harness::open_directory(
            directory,
            OperationsConfig::builder().build(),
            attested_native_parts(),
        );
        let reply = client(&healthy, &human("native-retry", "alice"))
            .produce_native_analysis(wire::ProduceNativeAnalysisRequest {
                parameters: parameters.into(),
                ..Default::default()
            })
            .await
            .unwrap()
            .into_owned();
        survives(&reply);
        assert!(reply.result.publication.outcome.is_some());
        assert_eq!(status(&healthy).await.namespaces.len(), 1);
    }
}

#[tokio::test]
async fn actual_native_production_and_complete_status_use_both_connect_codecs() {
    let (harness, parameters) = loaded();
    let who = llm("native-caller", "alice", "test-model");
    let request = wire::ProduceNativeAnalysisRequest {
        parameters: parameters.clone().into(),
        ..Default::default()
    };
    let response = client(&harness, &who)
        .produce_native_analysis(request.clone())
        .await
        .unwrap()
        .into_owned();
    survives(&response);
    assert_eq!(response.result.report.input, parameters.input);
    assert!(response.result.publication.outcome.is_some());
    assert!(response.result.cache.outcome.is_some());
    precision_fixtures::assert_small_call_graph(&response.result.report);
    let graph = response.result.report.call_graph.as_option().unwrap();
    let projected = status(&harness).await;
    assert_eq!(projected.selected, []);
    assert_eq!(projected.namespaces.len(), 1);
    check_status(
        &crate::support::status_of(harness.api.operations()),
        &projected,
    );
    let repeat_view = projected.revision.clone();
    let json = RawCall::send(
        &harness.transport,
        &who,
        &format!("{SERVICE}/ProduceNativeAnalysis"),
        &serde_json::to_string(&request).unwrap(),
    )
    .await
    .unwrap();
    let repeated: wire::ProduceNativeAnalysisResponse = serde_json::from_str(&json).unwrap();
    assert_eq!(repeated.result.namespace_id, response.result.namespace_id);
    assert_eq!(repeated.result.read_revision, repeat_view);
    assert_eq!(repeated.result.report.call_graph.as_option(), Some(graph));
    assert_eq!(status(&harness).await.selected, []);
    harness.api.operations().checkpoint().unwrap();
    let reopened =
        harness.reopened_with_parts(OperationsConfig::builder().build(), attested_native_parts());
    let restarted = client(&reopened, &who)
        .produce_native_analysis(request)
        .await
        .unwrap()
        .into_owned();
    assert_eq!(restarted.result.report.call_graph.as_option(), Some(graph));
}

#[tokio::test]
async fn exact_human_selection_restart_recompute_and_deselection_preserve_actual_views() {
    let (harness, parameters) = loaded();
    let who = human("native-selection", "alice");
    let before = status(&harness).await;
    let selection = wire::SelectNativeAnalysisRequest {
        parameters: parameters.into(),
        expected_revision: before.revision.clone(),
        ..Default::default()
    };
    let selected_response = client(&harness, &who)
        .select_native_analysis(selection.clone())
        .await
        .unwrap()
        .into_owned();
    survives(&selected_response);
    assert!(selected_response.receipt.is_set());
    assert_eq!(
        selected_response.receipt.sequence,
        harness
            .api
            .operations()
            .project()
            .journal()
            .last_sequence()
            .unwrap()
            .get()
    );
    let selected = status(&harness).await;
    assert_eq!(selected.selected.len(), 1);
    assert_eq!(
        client(&harness, &who)
            .select_native_analysis(selection)
            .await
            .unwrap_err()
            .code,
        ErrorCode::Aborted
    );
    harness.api.operations().checkpoint().unwrap();
    let reopened =
        harness.reopened_with_parts(OperationsConfig::builder().build(), attested_native_parts());
    let pending = status(&reopened).await;
    assert_eq!(pending.selected, selected.selected);
    let rebuilt = client(&reopened, &who)
        .recompute_selected_analysis_with_response_budget(
            wire::RecomputeSelectedAnalysisRequest::default(),
        )
        .await
        .unwrap()
        .into_owned();
    survives(&rebuilt);
    assert!(!rebuilt.stop.is_set());
    assert_eq!(rebuilt.results.len(), 1);
    let Some(wire::native_recompute_result::Outcome::Published(result)) =
        &rebuilt.results[0].outcome
    else {
        panic!("actual native reconstruction must publish its accepted result")
    };
    assert_eq!(result.read_revision, rebuilt.results[0].observed_revision);
    assert_eq!(result.report.input, pending.selected[0].request.input);
    let current = status(&reopened).await;
    check_status(
        &crate::support::status_of(reopened.api.operations()),
        &current,
    );
    let deselect = wire::DeselectNativeAnalysisRequest {
        namespace_id: current.selected[0].namespace_id.clone(),
        expected_revision: current.revision.clone(),
        ..Default::default()
    };
    let deselected_json = RawCall::send(
        &reopened.transport,
        &who,
        &format!("{SERVICE}/DeselectNativeAnalysis"),
        &serde_json::to_string(&deselect).unwrap(),
    )
    .await
    .unwrap();
    let deselected_response: wire::DeselectNativeAnalysisResponse =
        serde_json::from_str(&deselected_json).unwrap();
    survives(&deselected_response);
    assert!(deselected_response.receipt.is_set());
    assert_eq!(
        deselected_response.receipt.sequence,
        reopened
            .api
            .operations()
            .project()
            .journal()
            .last_sequence()
            .unwrap()
            .get()
    );
    let after = status(&reopened).await;
    assert_eq!(after.selected, []);
    assert_eq!(after.namespaces.len(), 1);
}

#[tokio::test]
async fn nonhuman_selection_invalid_parameters_and_forged_incarnation_never_mutate() {
    let (harness, parameters) = loaded();
    let original = status(&harness).await;
    let before = harness
        .api
        .operations()
        .project()
        .journal()
        .last_sequence()
        .unwrap();
    let request = wire::SelectNativeAnalysisRequest {
        parameters: parameters.clone().into(),
        expected_revision: original.revision.clone(),
        ..Default::default()
    };
    assert_eq!(
        client(&harness, &llm("native-selection", "alice", "model"))
            .select_native_analysis(request.clone())
            .await
            .unwrap_err()
            .code,
        ErrorCode::PermissionDenied
    );
    let mut invalid = request.clone();
    invalid.parameters = wire::NativeAnalysisParameters {
        minimum_string_characters: Some(0),
        ..parameters
    }
    .into();
    assert_eq!(
        client(&harness, &human("native-selection", "alice"))
            .select_native_analysis(invalid)
            .await
            .unwrap_err()
            .code,
        ErrorCode::InvalidArgument
    );
    let mut foreign = request;
    let mut revision = original.revision.as_option().unwrap().clone();
    revision.incarnation =
        precision_binary_model::InputIdentity::of_content(b"foreign-store").to_string();
    foreign.expected_revision = revision.into();
    assert_eq!(
        client(&harness, &human("native-selection", "alice"))
            .select_native_analysis(foreign)
            .await
            .unwrap_err()
            .code,
        ErrorCode::Aborted
    );
    assert_eq!(
        harness
            .api
            .operations()
            .project()
            .journal()
            .last_sequence()
            .unwrap(),
        before
    );
    assert_eq!(status(&harness).await, original);
}
