use super::super::super::admission::NativeProjectionAdmission;
use super::super::super::reply_output::NativeReplyOutput;
use super::super::super::test_support::{bound, initiating_response};
use super::super::{NativeReplyEncoding, PassBudget, ReportEncodingWork, ResponseEncoding};
use super::*;
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use std::error::Error;
use std::sync::Arc;
use wire::native_recompute_result::Outcome;

fn mixed_response() -> wire::RecomputeSelectedAnalysisResponse {
    let refusal = wire::NativeOperationRefusal {
        code: "failed_precondition".into(),
        message: "é \"}, {\\\n[ ]".repeat(4),
        ..Default::default()
    };
    let report = wire::AnalyzeStaticResponse {
        functions: (1..=12)
            .map(|entry| wire::StaticFunctionCandidate {
                entry,
                blocks: vec![wire::StaticBasicBlock {
                    start: entry,
                    end_exclusive: u64::MAX,
                    successors: vec![wire::FlowEdge {
                        target: Some(0),
                        ..Default::default()
                    }],
                    ..Default::default()
                }],
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    wire::RecomputeSelectedAnalysisResponse {
        results: vec![
            wire::NativeRecomputeResult {
                outcome: Some(Outcome::Refused(Box::new(refusal.clone()))),
                ..Default::default()
            },
            wire::NativeRecomputeResult {
                namespace_id: "x".repeat(64),
                outcome: Some(Outcome::Published(Box::new(wire::NativeAnalysisResult {
                    report: report.into(),
                    ..Default::default()
                }))),
                ..Default::default()
            },
        ],
        stop: refusal.into(),
        ..initiating_response()
    }
}

fn item_lengths(response: &wire::RecomputeSelectedAnalysisResponse) -> Vec<u64> {
    response
        .results
        .iter()
        .map(|item| connectrpc::codec::encode_json(item).unwrap().len() as u64)
        .collect()
}

#[test]
fn the_generated_encoder_keeps_the_exact_bytes_and_every_individual_limit() {
    let response = mixed_response();
    let expected = connectrpc::codec::encode_json(&response).unwrap();
    let exact = item_lengths(&response);
    let mut buffer = vec![0; expected.len()];
    let written = JsonItemChecks::encode(&response, &exact, &mut buffer).unwrap();
    assert_eq!(written, expected.len() as u64);
    assert_eq!(buffer, expected);
    for index in 0..exact.len() {
        let mut limits = exact.clone();
        limits[index] -= 1;
        limits[1 - index] += 1;
        let error = JsonItemChecks::encode(&response, &limits, &mut buffer).unwrap_err();
        assert_eq!(error.code, connectrpc::ErrorCode::Internal);
        assert!(matches!(
            error.source().unwrap().downcast_ref::<NativeProjectionError>(),
            Some(NativeProjectionError::ResponseExceedsReservation { reserved, actual })
                if *reserved == limits[index] && *actual == exact[index]
        ));
    }
}

#[test]
fn terminal_only_replies_match_the_codec_and_inconsistent_storage_fails_closed() {
    let mut response = mixed_response();
    response.results.clear();
    let expected = connectrpc::codec::encode_json(&response).unwrap();
    let mut buffer = vec![0; expected.len()];
    let error = JsonItemChecks::encode(&response, &[1], &mut buffer).unwrap_err();
    assert!(matches!(
        error
            .source()
            .unwrap()
            .downcast_ref::<NativeProjectionError>(),
        Some(NativeProjectionError::ItemCount {
            reserved: 1,
            completed: 0
        })
    ));
    assert!(buffer.iter().all(|byte| *byte == 0));
    let written = JsonItemChecks::encode(&response, &[], &mut buffer).unwrap();
    assert_eq!(written, expected.len() as u64);
    assert_eq!(buffer, expected);
    buffer.pop();
    let error = JsonItemChecks::encode(&response, &[], &mut buffer).unwrap_err();
    assert_eq!(error.code, connectrpc::ErrorCode::Internal);
    assert!(error.source().unwrap().is::<serde_json::Error>());
}

#[test]
fn an_unreserved_result_cannot_grow_the_limit_storage_during_completion() {
    let mut retained = NativeReplyEncoding::default();
    let error = retained
        .bind_item(
            &wire::NativeRecomputeResult::default(),
            ResponseEncoding::json(),
            1,
        )
        .unwrap_err();
    assert!(matches!(
        error
            .source()
            .unwrap()
            .downcast_ref::<NativeProjectionError>(),
        Some(NativeProjectionError::CompletionCapacity {
            reserved: 0,
            required: 1
        })
    ));
    assert_eq!(retained.json_item_limits.capacity(), 0);
}

#[test]
fn one_admitted_traversal_checks_and_emits_the_complete_reply_after_exhaustion() {
    let response = mixed_response();
    let expected = connectrpc::codec::encode_json(&response).unwrap();
    let lengths = item_lengths(&response);
    let Some(Outcome::Published(result)) = &response.results[1].outcome else {
        panic!("the second item must carry a published report");
    };
    let mut work = ReportEncodingWork::of(&result.report, || Ok(())).unwrap();
    // Two results, two refusals, the published result and its report, attribution and its minimal level.
    work.message_slots += 8;
    let entries = (1 + work.message_slots + work.scalar_values) as u64;
    let encoding = ResponseEncoding::json();
    for limit in [entries - 1, entries] {
        let bounds = ResourceBounds::builder().entry_count(limit).build();
        let (_owner, context) = NativeProjectionAdmission::owned_context(
            &bounds,
            Arc::new(precision_clock::SystemClock),
        );
        let mut budget = PassBudget::new(&context);
        let mut retained = NativeReplyEncoding::default();
        let mut output = NativeReplyOutput::default();
        budget.charge_storage::<NativeReplyEncoding>(0).unwrap();
        budget.charge_storage::<NativeReplyOutput>(0).unwrap();
        NativeReplyOutput::reserve_completion::<wire::RecomputeSelectedAnalysisResponse>(
            encoding,
            &mut budget,
        )
        .unwrap();
        output.reserve(expected.len() as u64, &mut budget).unwrap();
        for count in 0..lengths.len() {
            retained.reserve_item(count, encoding, &mut budget).unwrap();
        }
        let admission = retained.reserve_recompute(work, encoding, &mut budget);
        if limit < entries {
            let error = crate::ErrorCodes::of(admission.unwrap_err());
            assert_eq!(
                bound(&error),
                &ResourceBoundError::LimitReached {
                    bound: ResourceBound::EntryCount,
                    limit,
                    attempted: entries,
                }
            );
            assert!(output.as_mut_slice().iter().all(|byte| *byte == 0));
            continue;
        }
        admission.unwrap();
        retained
            .reserve_recompute(work, encoding, &mut budget)
            .unwrap();
        budget.charge_payload(usize::MAX).unwrap_err();
        let allocation = allocation_counter::measure(|| {
            for (item, &length) in response.results.iter().zip(&lengths) {
                retained.bind_item(item, encoding, length).unwrap();
            }
            let written = retained
                .emit_recompute(
                    &response,
                    encoding,
                    output.as_mut_slice(),
                    expected.len() as u64,
                )
                .unwrap();
            assert_eq!(written, expected.len());
        });
        assert_eq!(allocation.bytes_total, work.json_scalar_bytes as u64);
        assert_eq!(allocation.count_total, work.scalar_values as u64);
        assert_eq!(output.as_mut_slice(), &expected[..]);
        let error = retained
            .emit_recompute(
                &response,
                encoding,
                output.as_mut_slice(),
                expected.len() as u64 - 1,
            )
            .unwrap_err();
        assert!(matches!(
            error.source().unwrap().downcast_ref::<NativeProjectionError>(),
            Some(NativeProjectionError::ResponseExceedsReservation { reserved, actual })
                if *reserved + 1 == *actual && *actual == expected.len() as u64
        ));
    }
}

#[test]
fn a_second_limit_slot_has_to_fit_beside_the_admitted_prefix_and_its_stop() {
    use super::super::super::error::NativeReplyStorageError;
    use crate::errors::NativeResponseMeasurementError;
    use precision_pass_host::COLLECTION_OVERHEAD_BYTES;

    let mut response = mixed_response();
    response.results.reverse();
    let Some(Outcome::Published(result)) = &response.results[0].outcome else {
        panic!("the committed prefix must contain the published report");
    };
    let mut work = ReportEncodingWork::of(&result.report, || Ok(())).unwrap();
    work.message_slots += 8;
    let encoding = ResponseEncoding::json();
    let complete = connectrpc::codec::encode_json(&response).unwrap();
    let lengths = item_lengths(&response);
    let mut prefix = response.clone();
    prefix.results.truncate(1);
    let stopped = connectrpc::codec::encode_json(&prefix).unwrap();

    let first = |budget: &mut PassBudget<'_>| {
        let mut retained = NativeReplyEncoding::default();
        let mut output = NativeReplyOutput::default();
        budget.charge_storage::<NativeReplyEncoding>(0).unwrap();
        budget.charge_storage::<NativeReplyOutput>(0).unwrap();
        NativeReplyOutput::reserve_completion::<wire::RecomputeSelectedAnalysisResponse>(
            encoding, budget,
        )
        .unwrap();
        output.reserve(complete.len() as u64, budget).unwrap();
        retained.reserve_recompute(work, encoding, budget).unwrap();
        retained.reserve_item(0, encoding, budget).unwrap();
        assert_eq!(retained.json_item_limits.capacity(), 1);
        (retained, output)
    };
    let (_owner, context) = NativeProjectionAdmission::owned_context(
        &ResourceBounds::default(),
        Arc::new(precision_clock::SystemClock),
    );
    let mut probe = PassBudget::new(&context);
    drop(first(&mut probe));
    // The second limit needs one new slot and a replacement preserving the first.
    let slot = 2 * size_of::<u64>()
        + COLLECTION_OVERHEAD_BYTES
        + NativeResponseMeasurementError::source_storage_bytes::<NativeReplyStorageError>();
    let required = probe.charged_bytes() + slot as u64;
    for limit in [required - 1, required] {
        let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
        let (_owner, context) = NativeProjectionAdmission::owned_context(
            &bounds,
            Arc::new(precision_clock::SystemClock),
        );
        let mut budget = PassBudget::new(&context);
        let (mut retained, mut output) = first(&mut budget);
        let next = retained.reserve_item(1, encoding, &mut budget);
        let (actual, expected) = if limit == required {
            next.unwrap();
            (&response, &complete)
        } else {
            let error = crate::ErrorCodes::of(next.unwrap_err());
            assert_eq!(
                bound(&error),
                &ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory,
                    limit,
                    attempted: required,
                }
            );
            assert_eq!(retained.json_item_limits.capacity(), 1);
            (&prefix, &stopped)
        };
        for (item, &length) in actual.results.iter().zip(&lengths) {
            retained.bind_item(item, encoding, length).unwrap();
        }
        let written = retained
            .emit_recompute(
                actual,
                encoding,
                output.as_mut_slice(),
                expected.len() as u64,
            )
            .unwrap();
        assert_eq!(output.finish(written), *expected);
    }
}
