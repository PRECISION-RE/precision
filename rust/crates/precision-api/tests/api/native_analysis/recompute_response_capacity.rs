use super::support::{SERVICE, native_http_call, recomputed, recomputed_with_offer};
use crate::support::{Harness, attested_native_parts, human, status_of, survives};
use buffa::Message;
use http::{StatusCode, header};
use precision_contract::precision::analysis::v1 as wire;
use precision_journal::NamespaceState;
use precision_operations::{InvocationState, OperationsConfig};
use precision_resource_bounds::{ResourceBound, ResourceBounds};
use precision_store::{Store, StoreRead};

fn many_independent_call_targets() -> Vec<u8> {
    const CALLS: usize = 128;
    const CALL_BYTES: usize = 5;
    let targets = CALLS * CALL_BYTES + 1;
    let mut code = Vec::new();
    for ordinal in 0..CALLS {
        let next = code.len() + CALL_BYTES;
        let relative = i32::try_from(targets + ordinal - next).unwrap();
        code.push(0xe8);
        code.extend_from_slice(&relative.to_le_bytes());
    }
    code.push(0xc3);
    code.extend(std::iter::repeat_n(0xc3, CALLS));
    precision_fixtures::small_image_with_code(&code)
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
async fn a_finite_client_offer_admits_the_exact_prepaid_native_response_boundary() {
    const PROBE_OFFER: u64 = 16_384;

    #[derive(Debug)]
    enum BoundaryCheck {
        Measure,
        MeasureAtReportedWidth,
        Below,
        Exact,
    }

    let who = human("response-capacity", "alice");
    let server_limit = ResourceBounds::default().limit(ResourceBound::ApiResponseSize);
    for json in [false, true] {
        let mut required: Option<u64> = None;
        for check in [
            BoundaryCheck::Measure,
            BoundaryCheck::MeasureAtReportedWidth,
            BoundaryCheck::Below,
            BoundaryCheck::Exact,
        ] {
            let offer = match check {
                BoundaryCheck::Measure => PROBE_OFFER,
                BoundaryCheck::MeasureAtReportedWidth | BoundaryCheck::Below => {
                    required.expect("an earlier refusal reports the prepaid size") - 1
                }
                BoundaryCheck::Exact => required.expect("the prepaid boundary is known"),
            };
            let expect_publication = matches!(check, BoundaryCheck::Exact);
            assert!(offer < server_limit);
            let bounds = ResourceBounds::builder()
                .project_record_size_bytes(1_048_576)
                .build();
            let harness = Harness::with_parts_on(
                OperationsConfig::builder().bounds(bounds).build(),
                attested_native_parts(),
                std::sync::Arc::new(precision_clock::ManualClock::new()),
            );
            let operations = harness.api.operations();
            let path = harness.directory.root().join("exact-response-boundary.exe");
            std::fs::write(&path, many_independent_call_targets()).unwrap();
            let input = operations
                .load_input(&path, &who)
                .unwrap()
                .continue_value()
                .expect("the test input loads")
                .image()
                .identity();
            let revision = status_of(operations).revision;
            operations
                .select_native_analysis(input, &[], 4, revision, &who)
                .unwrap()
                .continue_value()
                .expect("test operation completed");
            let before = status_of(operations);
            let request = wire::RecomputeSelectedAnalysisRequest {
                max_response_bytes: Some(offer),
                ..Default::default()
            };
            let body = if json {
                serde_json::to_vec(&request).unwrap()
            } else {
                request.encode_to_vec()
            };
            let response = native_http_call(
                &harness.transport,
                &who,
                &format!("{SERVICE}/RecomputeSelectedAnalysisWithResponseBudget"),
                &body,
                json,
                true,
            )
            .await;
            assert_eq!(response.status(), StatusCode::OK);
            assert!(!response.headers().contains_key(header::CONTENT_ENCODING));
            let response_bytes = u64::try_from(response.body().len()).unwrap();
            assert!(response_bytes <= offer);
            let decoded: wire::RecomputeSelectedAnalysisResponse = if json {
                serde_json::from_slice(response.body()).unwrap()
            } else {
                wire::RecomputeSelectedAnalysisResponse::decode_from_slice(response.body()).unwrap()
            };
            assert!(!decoded.stop.is_set());
            let [result] = decoded.results.as_slice() else {
                panic!("the sole selected namespace must receive an outcome")
            };
            let after = status_of(operations);
            assert_eq!(after.selected, before.selected);
            assert_eq!(after.revision.canonical, before.revision.canonical);
            assert_eq!(after.invocations.len(), 1);
            if expect_publication {
                let Some(wire::native_recompute_result::Outcome::Published(publication)) =
                    &result.outcome
                else {
                    panic!("the exact finite offer admits the publication: {result:?}")
                };
                assert!(publication.report.is_set());
                assert!(publication.publication.is_set());
                assert_eq!(after.catalog.namespaces.len(), 1);
            } else {
                let Some(wire::native_recompute_result::Outcome::Refused(refusal)) =
                    &result.outcome
                else {
                    panic!("the insufficient offer must refuse the publication: {result:?}")
                };
                assert_eq!(refusal.code, "resource_exhausted");
                let details = refusal.response_capacity.as_option().unwrap();
                assert_eq!(details.client_limit_bytes, Some(offer));
                assert_eq!(details.effective_limit_bytes, offer);
                assert_eq!(details.server_limit_bytes, server_limit);
                assert_eq!(
                    details.phase,
                    wire::NativeResponseCapacityPhase::CandidateSuccess
                );
                assert_eq!(details.scope, wire::NativeResponseCapacityScope::Singleton);
                assert!(details.terminal_reservation_bytes > 0);
                assert_eq!(
                    details.cumulative_reservation_bytes,
                    details.singleton_reservation_bytes
                );
                assert!(details.singleton_reservation_bytes > offer);
                match check {
                    BoundaryCheck::Measure | BoundaryCheck::MeasureAtReportedWidth => {
                        // The terminal outcome includes the encoded client offer.
                        required = Some(details.singleton_reservation_bytes);
                    }
                    BoundaryCheck::Below => {
                        assert_eq!(details.singleton_reservation_bytes, offer + 1);
                    }
                    BoundaryCheck::Exact => panic!("the exact offer publishes"),
                }
                assert_eq!(after.catalog, before.catalog);
                assert_eq!(after.attestations, before.attestations);
                assert_eq!(after.owners, before.owners);
            }
            println!(
                "native response boundary json={json} check={check:?} offer={offer} body={response_bytes} published={expect_publication}"
            );
        }
    }
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
async fn a_nonfitting_success_keeps_the_full_prefix_and_a_later_independent_publication() {
    const RESPONSE_CAP: u64 = 16_384;
    let who = human("response-capacity", "alice");
    for json in [false, true] {
        let mut original_reports = None;
        let mut cumulative_capacity = None;
        for (limited, client_limited) in [(false, false), (true, false), (true, true)] {
            let effective_capacity = if client_limited {
                cumulative_capacity
                    .expect("the singleton probe measures both complete reservations")
            } else {
                RESPONSE_CAP
            };
            let client_offer = client_limited.then_some(effective_capacity);
            let server_capacity = if limited && !client_limited {
                RESPONSE_CAP
            } else {
                ResourceBounds::default().limit(ResourceBound::ApiResponseSize)
            };
            let bounds = ResourceBounds::builder()
                .project_record_size_bytes(1_048_576)
                .api_response_size_bytes(server_capacity)
                .build();
            let harness = Harness::with_parts_on(
                OperationsConfig::builder().bounds(bounds).build(),
                attested_native_parts(),
                std::sync::Arc::new(precision_clock::ManualClock::new()),
            );
            let operations = harness.api.operations();
            let large_path = harness.directory.root().join("large-native.exe");
            std::fs::write(&large_path, many_independent_call_targets()).unwrap();
            let large_input = operations
                .load_input(&large_path, &who)
                .unwrap()
                .continue_value()
                .expect("test operation completed")
                .image()
                .identity();
            let large_recipe = operations
                .native_recipe(large_input, &[], 4)
                .unwrap()
                .continue_value()
                .expect("test operation completed");
            let large_namespace = large_recipe.namespace().unwrap();
            let mut first = None;
            let mut last = None;
            for suffix in 0_u8..=u8::MAX {
                let path = harness
                    .directory
                    .root()
                    .join(format!("small-native-{suffix}.exe"));
                let mut bytes = precision_fixtures::import_thunk_image();
                bytes.push(suffix);
                std::fs::write(&path, bytes).unwrap();
                let input = operations
                    .load_input(&path, &who)
                    .unwrap()
                    .continue_value()
                    .expect("test operation completed")
                    .image()
                    .identity();
                let recipe = operations
                    .native_recipe(input, &[], 4)
                    .unwrap()
                    .continue_value()
                    .expect("test operation completed");
                let namespace = recipe.namespace().unwrap();
                if namespace < large_namespace && first.is_none() {
                    first = Some((namespace, input));
                }
                if namespace > large_namespace && last.is_none() {
                    last = Some((namespace, input));
                }
                if first.is_some() && last.is_some() {
                    break;
                }
            }
            let first = first.expect("actual small fixture before the large namespace");
            let last = last.expect("actual independent fixture after the large namespace");
            for (_, input) in [first, (large_namespace, large_input), last] {
                let revision = status_of(operations).revision;
                operations
                    .select_native_analysis(input, &[], 4, revision, &who)
                    .unwrap()
                    .continue_value()
                    .expect("test operation completed");
            }
            let before = status_of(operations);
            let response = recomputed_with_offer(&harness, &who, json, client_offer).await;
            survives(&response);
            let encoded = if json {
                connectrpc::codec::encode_json(&response).unwrap()
            } else {
                connectrpc::codec::encode_proto(&response).unwrap()
            };
            println!(
                "response capacity json={json} limited={limited} encoded={}",
                encoded.len()
            );
            assert_eq!(response.results.len(), 3);
            assert!(!response.stop.is_set());
            let order = [first.0, large_namespace, last.0];
            let mut reports = Vec::new();
            for (index, result) in response.results.iter().enumerate() {
                assert_eq!(result.namespace_id, order[index].identity().to_string());
                if limited && index == 1 {
                    let Some(wire::native_recompute_result::Outcome::Refused(refusal)) =
                        &result.outcome
                    else {
                        panic!("large candidate must be refused before publication")
                    };
                    assert_eq!(refusal.code, "resource_exhausted");
                    assert!(refusal.message.contains("response reservation"));
                    let details = refusal.response_capacity.as_option().expect(
                        "an admitted response-capacity refusal retains its structured figures",
                    );
                    assert_eq!(details.namespace_id, result.namespace_id);
                    assert_eq!(details.server_limit_bytes, server_capacity);
                    assert_eq!(details.client_limit_bytes, client_offer);
                    assert_eq!(details.effective_limit_bytes, effective_capacity);
                    let prefix = wire::RecomputeSelectedAnalysisResponse {
                        initiated_by: response.initiated_by.clone(),
                        results: response.results[..index].to_vec(),
                        ..Default::default()
                    };
                    let prefix_bytes = if json {
                        connectrpc::codec::encode_json(&prefix).unwrap()
                    } else {
                        connectrpc::codec::encode_proto(&prefix).unwrap()
                    };
                    assert_eq!(details.committed_prefix_bytes, prefix_bytes.len() as u64);
                    assert_eq!(
                        details.committed_prefix_bytes
                            + details.terminal_reservation_bytes
                            + details.residual_bytes,
                        effective_capacity
                    );
                    assert!(details.terminal_reservation_bytes > 0);
                    if client_limited {
                        assert!(details.singleton_reservation_bytes <= effective_capacity);
                        assert_eq!(details.scope, wire::NativeResponseCapacityScope::Cumulative);
                    } else {
                        assert!(details.singleton_reservation_bytes > effective_capacity);
                        assert_eq!(details.scope, wire::NativeResponseCapacityScope::Singleton);
                        cumulative_capacity = Some(
                            details.singleton_reservation_bytes
                                + (details.cumulative_reservation_bytes
                                    - details.singleton_reservation_bytes)
                                    / 2,
                        );
                    }
                    assert!(details.cumulative_reservation_bytes > effective_capacity);
                    assert!(
                        details.cumulative_reservation_bytes > details.singleton_reservation_bytes
                    );
                    assert_eq!(
                        details.phase,
                        wire::NativeResponseCapacityPhase::CandidateSuccess
                    );
                    continue;
                }
                let Some(wire::native_recompute_result::Outcome::Published(publication)) =
                    &result.outcome
                else {
                    panic!("complete independently fitting publication")
                };
                assert_eq!(publication.namespace_id, result.namespace_id);
                assert_eq!(publication.read_revision, result.observed_revision);
                assert!(publication.publication.is_set());
                assert!(publication.cache.is_set());
                assert!(publication.report.is_set());
                if index != 1 {
                    reports.push(publication.report.clone());
                }
            }
            if limited {
                assert!(encoded.len() as u64 <= effective_capacity);
                assert_eq!(Some(&reports), original_reports.as_ref());
            } else {
                assert!(encoded.len() as u64 > RESPONSE_CAP);
                original_reports = Some(reports);
            }
            let after = status_of(operations);
            assert_eq!(after.revision.canonical, before.revision.canonical);
            assert_eq!(after.selected, before.selected);
            assert_eq!(after.invocations.len(), 3);
            assert_eq!(
                after
                    .catalog
                    .namespaces
                    .values()
                    .filter(|held| *held.state() == NamespaceState::Current)
                    .count(),
                if limited { 2 } else { 3 }
            );
            if limited {
                assert!(!after.catalog.namespaces.contains_key(&large_namespace));
                assert!(matches!(
                    after
                        .invocations
                        .iter()
                        .find(|held| held.namespace == large_namespace)
                        .unwrap()
                        .state,
                    InvocationState::Refused { .. }
                ));
            }
            let directory = harness.into_directory();
            let path = directory
                .root()
                .join(precision_project::constants::LOCAL_STATE_DIRECTORY)
                .join(precision_project::constants::STORE_FILE_NAME);
            let store = precision_store_redb::RedbStore::open(&path).unwrap();
            let reader = store.read().unwrap();
            let cached = reader
                .scan_from(precision_journal::constants::CACHE_RESULTS_TABLE, &[], 4)
                .unwrap();
            let stamps = reader
                .scan_from(precision_journal::constants::CACHE_STAMPS_TABLE, &[], 4)
                .unwrap();
            assert_eq!(cached.len(), if limited { 2 } else { 3 });
            assert_eq!(stamps.len(), cached.len());
            assert_eq!(
                cached
                    .iter()
                    .map(precision_store::KeyValue::key)
                    .collect::<Vec<_>>(),
                stamps
                    .iter()
                    .map(precision_store::KeyValue::key)
                    .collect::<Vec<_>>()
            );
            let inputs = cached
                .iter()
                .map(|row| {
                    precision_project_format::decode_record::<precision_journal::CacheIdentity>(
                        row.key(),
                    )
                    .unwrap()
                    .input()
                    .to_owned()
                })
                .collect::<Vec<_>>();
            assert_eq!(inputs.contains(&large_input), !limited);
            assert!(inputs.contains(&first.1));
            assert!(inputs.contains(&last.1));
        }
    }
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
async fn a_nonfitting_guaranteed_failure_stops_before_decoder_and_invocation() {
    use crate::support::counted_attested_native_parts;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    const RESPONSE_CAP: u64 = 1024;
    let who = human("failure-capacity", "alice");
    for json in [false, true] {
        let calls = Arc::new(AtomicUsize::new(0));
        let harness = Harness::with_parts(
            OperationsConfig::builder()
                .bounds(
                    ResourceBounds::builder()
                        .api_response_size_bytes(RESPONSE_CAP)
                        .build(),
                )
                .build(),
            counted_attested_native_parts(Arc::clone(&calls)),
        );
        let path = harness.directory.root().join("failure-capacity-native.exe");
        std::fs::write(&path, precision_fixtures::import_thunk_image()).unwrap();
        let operations = harness.api.operations();
        let input = operations
            .load_input(&path, &who)
            .unwrap()
            .continue_value()
            .expect("test operation completed")
            .image()
            .identity();
        let revision = status_of(operations).revision;
        operations
            .select_native_analysis(input, &[], 4, revision, &who)
            .unwrap()
            .continue_value()
            .expect("test operation completed");
        let before = status_of(operations);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        let response = recomputed(&harness, &who, json).await;
        let after = status_of(operations);
        eprintln!(
            "failure-wire admission json={json} decoder={} outcomes={} stop={:?} before={:?} after={:?}",
            calls.load(Ordering::SeqCst),
            response.results.len(),
            response.stop,
            before.revision,
            after.revision
        );
        assert_eq!(
            calls.load(Ordering::SeqCst),
            0,
            "no decoder before guaranteed failure capacity is admitted"
        );
        assert_eq!(after.revision, before.revision);
        assert_eq!(after.catalog, before.catalog);
        assert_eq!(after.selected, before.selected);
        assert!(before.invocations.is_empty());
        assert!(after.invocations.is_empty());
        assert_eq!(response.results.len(), 0);
        let stop = response.stop.as_option().unwrap();
        assert_eq!(stop.code, "resource_exhausted");
        assert!(
            stop.message
                .contains("resource bound api-response-size reached")
        );
        assert!(stop.message.contains("limit is 1024 bytes"));
        let details = stop
            .response_capacity
            .as_option()
            .expect("admitted global capacity facts");
        assert_eq!(
            details.namespace_id,
            before.selected[0].namespace.identity().to_string()
        );
        assert_eq!(details.server_limit_bytes, RESPONSE_CAP);
        assert_eq!(details.client_limit_bytes, None);
        assert_eq!(details.effective_limit_bytes, RESPONSE_CAP);
        assert_eq!(
            details.phase,
            wire::NativeResponseCapacityPhase::GuaranteedOutcome
        );
        assert_eq!(details.scope, wire::NativeResponseCapacityScope::Singleton);
        assert!(details.singleton_reservation_bytes > RESPONSE_CAP);
        assert_eq!(
            details.singleton_reservation_bytes,
            details.cumulative_reservation_bytes
        );
        let empty = wire::RecomputeSelectedAnalysisResponse {
            initiated_by: response.initiated_by.clone(),
            ..Default::default()
        };
        let empty_bytes = if json {
            connectrpc::codec::encode_json(&empty).unwrap()
        } else {
            connectrpc::codec::encode_proto(&empty).unwrap()
        };
        assert_eq!(details.committed_prefix_bytes, empty_bytes.len() as u64);
        assert_eq!(
            details.committed_prefix_bytes
                + details.terminal_reservation_bytes
                + details.residual_bytes,
            RESPONSE_CAP
        );
        let encoded = if json {
            connectrpc::codec::encode_json(&response).unwrap()
        } else {
            connectrpc::codec::encode_proto(&response).unwrap()
        };
        assert!(encoded.len() as u64 <= RESPONSE_CAP);
        let directory = harness.into_directory();
        let path = directory
            .root()
            .join(precision_project::constants::LOCAL_STATE_DIRECTORY)
            .join(precision_project::constants::STORE_FILE_NAME);
        let store = precision_store_redb::RedbStore::open(&path).unwrap();
        let reader = store.read().unwrap();
        for table in [
            precision_journal::constants::CACHE_RESULTS_TABLE,
            precision_journal::constants::CACHE_STAMPS_TABLE,
        ] {
            assert_eq!(reader.scan_from(table, &[], 1).unwrap().len(), 0);
        }
    }
}
