use super::*;

#[path = "descriptor_cases.rs"]
mod descriptor_cases;

#[test]
fn every_descriptor_report_branch_matches_actual_generated_work() {
    let (cases, coverage) = descriptor_cases::report_cases();
    eprintln!(
        "descriptor report cases={} covered_shapes={}",
        cases.len(),
        coverage.len()
    );
    for (index, source) in cases.into_iter().enumerate() {
        let report: wire::AnalyzeStaticResponse = serde_json::from_value(source).unwrap();
        let work = ReportEncodingWork::of(&report, || Ok(())).unwrap();
        let mut cache = buffa::SizeCache::with_spill_buffer(Vec::with_capacity(work.message_slots));
        let protobuf = allocation_counter::measure(|| {
            buffa::checked_encode_size(buffa::Message::compute_size(&report, &mut cache)).unwrap();
        });
        assert_eq!(protobuf.count_total, 0, "case {index}");
        assert_eq!(cache.reserve(), work.message_slots, "case {index}");
        let json = allocation_counter::measure(|| {
            crate::mapping::response::ResponseEncoding::json_length(&report).unwrap();
        });
        assert_eq!(json.count_total, work.scalar_values as u64, "case {index}");
        assert_eq!(
            json.bytes_total, work.json_scalar_bytes as u64,
            "case {index}"
        );
        assert!(
            json.bytes_max <= u64::MAX.to_string().len() as u64,
            "case {index}"
        );
    }
}

#[test]
fn scalar_decimal_widths_match_actual_generated_allocation() {
    let mut values = vec![0, 1, u64::MAX];
    let mut power = 1_u64;
    while let Some(next) = power.checked_mul(10) {
        values.extend([next - 1, next]);
        power = next;
    }
    for value in values {
        let mut work = ReportEncodingWork::default();
        work.unsigned(value, &mut || Ok(())).unwrap();
        let wire = wire::StaticSeedEvidence {
            source: Some(value),
            ..Default::default()
        };
        let measured = allocation_counter::measure(|| {
            crate::mapping::response::ResponseEncoding::json_length(&wire).unwrap();
        });
        assert_eq!(measured.count_total, 1);
        assert_eq!(
            measured.bytes_total, work.json_scalar_bytes as u64,
            "value {value}"
        );
    }
}

#[test]
fn traversal_uses_the_original_cumulative_entry_budget_before_further_work() {
    use super::super::admission::NativeProjectionAdmission;
    use precision_pass_host::PassBudget;
    use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
    use std::sync::Arc;
    let bounds = ResourceBounds::builder().entry_count(2).build();
    let (_owner, context) =
        NativeProjectionAdmission::owned_context(&bounds, Arc::new(precision_clock::SystemClock));
    let mut budget = PassBudget::new(&context);
    budget.charge_entries(1).unwrap();
    let report = wire::AnalyzeStaticResponse {
        functions: vec![wire::StaticFunctionCandidate::default(); 100],
        ..Default::default()
    };
    let mut visits = 0;
    let failure = ReportEncodingWork::of(&report, || {
        visits += 1;
        budget.charge_entries(1)
    })
    .unwrap_err();
    assert_eq!(visits, 2);
    assert!(matches!(
        failure,
        NativeEncodingWorkError::Stopped(PassStop::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::EntryCount,
            limit: 2,
            attempted: 3
        }))
    ));
}

#[test]
fn traversal_deadline_retains_the_original_coordination_cause_and_public_code() {
    use super::super::admission::NativeProjectionAdmission;
    use precision_clock::ManualClock;
    use precision_pass_host::PassBudget;
    use precision_resource_bounds::ResourceBounds;
    use std::{error::Error, sync::Arc, time::Duration};
    let bounds = ResourceBounds::builder().pass_time_budget_ms(1).build();
    let clock = Arc::new(ManualClock::new());
    let (_owner, context) = NativeProjectionAdmission::owned_context(&bounds, clock.clone());
    let mut budget = PassBudget::new(&context);
    let report = wire::AnalyzeStaticResponse {
        functions: vec![wire::StaticFunctionCandidate::default(); 100],
        ..Default::default()
    };
    let mut visits = 0;
    let failure = ReportEncodingWork::of(&report, || {
        visits += 1;
        if visits == 2 {
            clock.advance(Duration::from_millis(2));
        }
        budget.charge_entries(1)
    })
    .unwrap_err();
    assert_eq!(visits, 2);
    assert!(matches!(
        failure,
        NativeEncodingWorkError::Stopped(PassStop::DeadlineReached)
    ));
    let mapped = crate::ErrorCodes::of(ReportEncodingWork::failure(failure));
    assert_eq!(mapped.code, connectrpc::ErrorCode::DeadlineExceeded);
    let mut source: &(dyn Error + 'static) = &mapped;
    loop {
        if let Some(stop) = source.downcast_ref::<PassStop>() {
            assert!(matches!(stop, PassStop::DeadlineReached));
            break;
        }
        source = source
            .source()
            .expect("original coordination stop remains walkable");
    }
}

#[test]
fn protobuf_cache_storage_is_admitted_before_measurement_under_the_original_budget() {
    assert_storage_admission(connectrpc::CodecFormat::Proto, 4000);
}

#[test]
fn json_scalar_storage_is_admitted_before_measurement_under_the_original_budget() {
    assert_storage_admission(connectrpc::CodecFormat::Json, 20_000);
}

fn assert_storage_admission(codec: connectrpc::CodecFormat, payload_bytes: usize) {
    use super::super::{admission::NativeProjectionAdmission, test_support::bound};
    use connectrpc::CodecFormat;
    use precision_pass_host::PassBudget;
    use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
    use std::sync::Arc;
    let report = wire::AnalyzeStaticResponse {
        diagnostics: vec![
            wire::StaticAnalysisDiagnostic {
                address: u64::MAX,
                ..Default::default()
            };
            1000
        ],
        ..Default::default()
    };
    let exact = ReportEncodingWork::WORKSPACE_BYTES
        + crate::mapping::response::ResponseEncoding::new(codec).state_bytes()
        + 32
        + payload_bytes;
    for limit in [exact - 1, exact] {
        let bounds = ResourceBounds::builder()
            .pass_memory_bytes(limit as u64)
            .build();
        let (_owner, context) = NativeProjectionAdmission::owned_context(
            &bounds,
            Arc::new(precision_clock::SystemClock),
        );
        let mut budget = PassBudget::new(&context);
        budget.charge_payload(32).unwrap();
        let mut reached_after_measurement = false;
        let mut result = None;
        let allocation = allocation_counter::measure(|| {
            let measured = ReportEncodingWork::length(
                &report,
                crate::mapping::response::ResponseEncoding::new(codec),
                &mut budget,
            );
            if measured.is_ok() {
                reached_after_measurement = true;
            }
            result = Some(measured);
        });
        if limit == exact - 1 {
            assert!(!reached_after_measurement);
            let error = crate::ErrorCodes::of(result.unwrap().unwrap_err());
            assert_eq!(
                *bound(&error),
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory,
                    limit: limit as u64,
                    attempted: exact as u64
                }
            );
            assert!(allocation.bytes_total < payload_bytes as u64);
        } else {
            assert!(reached_after_measurement);
            let actual = match codec {
                CodecFormat::Proto => connectrpc::codec::encode_proto(&report).unwrap().len(),
                CodecFormat::Json => connectrpc::codec::encode_json(&report).unwrap().len(),
                _ => panic!("a case this test does not drive"),
            };
            assert_eq!(result.unwrap().unwrap(), actual as u64);
            assert_eq!(allocation.bytes_total, payload_bytes as u64);
            assert!(
                matches!(budget.charge_payload(1), Err(PassStop::Bound(ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit, attempted })) if limit == exact as u64 && attempted == exact as u64 + 1)
            );
        }
    }
}

#[test]
fn real_report_cache_slots_and_json_scalar_allocations_match_generated_code() {
    let resolution = wire::TransferResolution {
        address: u64::MAX,
        jump_addresses: vec![0, u64::MAX],
        ..Default::default()
    };
    let function = wire::StaticFunctionCandidate {
        entry: u64::MAX,
        evidence: vec![
            wire::StaticSeedEvidence {
                source: Some(0),
                ..Default::default()
            },
            wire::StaticSeedEvidence {
                source: Some(u64::MAX),
                ..Default::default()
            },
        ],
        blocks: vec![wire::StaticBasicBlock {
            start: u64::MAX,
            end_exclusive: 1,
            successors: vec![wire::FlowEdge {
                source: u64::MAX,
                target: Some(0),
                pointer_slot: Some(u64::MAX),
                resolution: resolution.into(),
                ..Default::default()
            }],
            ..Default::default()
        }],
        thunk: wire::TransferResolution {
            address: 1,
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let report = wire::AnalyzeStaticResponse {
        functions: vec![function; 100],
        ..Default::default()
    };
    let counted = ReportEncodingWork::of(&report, || Ok(())).unwrap();
    assert_eq!(counted.message_slots, 700);
    assert_eq!(counted.json_scalar_bytes, 14_500);
    let mut cache = buffa::SizeCache::with_spill_buffer(Vec::with_capacity(counted.message_slots));
    let protobuf = allocation_counter::measure(|| {
        buffa::checked_encode_size(buffa::Message::compute_size(&report, &mut cache)).unwrap();
    });
    assert_eq!(protobuf.count_total, 0);
    assert_eq!(cache.reserve(), counted.message_slots);
    let json = allocation_counter::measure(|| {
        crate::mapping::response::ResponseEncoding::json_length(&report).unwrap();
    });
    assert_eq!(json.count_total, 1200);
    assert_eq!(json.bytes_total, counted.json_scalar_bytes as u64);
    assert_eq!(json.bytes_max, 20);
}

#[test]
fn empty_report_and_checked_work_overflows_preserve_their_distinct_causes() {
    assert_eq!(
        ReportEncodingWork::of(&wire::AnalyzeStaticResponse::default(), || Ok(())).unwrap(),
        ReportEncodingWork::default()
    );
    let mut slots = ReportEncodingWork {
        message_slots: u32::MAX as usize,
        json_scalar_bytes: 0,
        ..Default::default()
    };
    assert!(
        matches!(slots.message(&wire::StaticSeedEvidence::default(), &mut || Ok(())), Err(NativeEncodingWorkError::MessageSlots { current }) if current == u32::MAX as usize)
    );
    let mut scalar = ReportEncodingWork {
        message_slots: 0,
        json_scalar_bytes: usize::MAX,
        ..Default::default()
    };
    assert!(matches!(
        scalar.unsigned(0, &mut || Ok(())),
        Err(NativeEncodingWorkError::ScalarBytes {
            current: usize::MAX,
            additional: 1
        })
    ));
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
fn measurement_failures_keep_complete_public_chains_with_finite_numeric_widths() {
    use std::error::Error;

    #[derive(Debug)]
    struct DiagnosticPass(precision_pass_host::PassIdentity);
    impl precision_pass_host::Pass for DiagnosticPass {
        type Output = ();
        fn identity(&self) -> &precision_pass_host::PassIdentity {
            &self.0
        }
        fn run(
            &self,
            context: &precision_pass_host::PassContext,
        ) -> Result<std::ops::ControlFlow<()>, precision_pass_host::PassStop> {
            context.checkpoint().map(std::ops::ControlFlow::Continue)
        }
    }
    #[derive(Debug)]
    struct CleanupRecord(bool);
    impl precision_pass_host::InFlightRecord for CleanupRecord {
        fn begin(
            &self,
            _: &precision_pass_host::PassIdentity,
        ) -> Result<(), precision_pass_host::RecordError> {
            Ok(())
        }
        fn end(
            &self,
            _: &precision_pass_host::PassIdentity,
        ) -> Result<(), precision_pass_host::RecordError> {
            if self.0 {
                Err(precision_pass_host::RecordError::clear_failed(
                    std::io::Error::other(
                        "private cleanup cause must stay outside the public chain",
                    ),
                ))
            } else {
                Ok(())
            }
        }
    }
    let pass = DiagnosticPass(
        precision_pass_host::PassIdentity::built_in(
            precision_static_analysis::RECURSIVE_ANALYSIS_PASS_NAME,
        )
        .unwrap(),
    );
    for cleanup in [false, true] {
        assert_eq!(usize::BITS, 64);
        let allocator = Vec::<u8>::new().try_reserve_exact(usize::MAX).unwrap_err();
        let cases = [
            (
                NativeEncodingWorkError::MessageSlots {
                    current: usize::MAX,
                },
                "protobuf size-cache slot after 18446744073709551615 messages exceeds its counter",
                213,
            ),
            (
                NativeEncodingWorkError::ScalarBytes {
                    current: usize::MAX,
                    additional: usize::MAX,
                },
                "JSON scalar storage 18446744073709551615 plus 18446744073709551615 bytes exceeds its counter",
                225,
            ),
            (
                NativeEncodingWorkError::ScalarValues {
                    current: usize::MAX,
                    additional: usize::MAX,
                },
                "JSON scalar count 18446744073709551615 plus 18446744073709551615 values exceeds its counter",
                224,
            ),
            (
                NativeEncodingWorkError::CacheBytes { slots: usize::MAX },
                "protobuf cache storage for 18446744073709551615 message slots exceeds its byte counter",
                219,
            ),
            (
                NativeEncodingWorkError::CacheAllocation {
                    slots: usize::MAX,
                    source: allocator,
                },
                "protobuf cache for 18446744073709551615 message slots cannot be allocated: memory allocation failed because the computed capacity exceeded the collection's maximum",
                296,
            ),
        ];
        let namespace = precision_claims::NamespaceId::new(
            precision_binary_model::InputIdentity::of_content(b"capacity-width"),
        );
        let capacity = super::super::error::NativeResponseCapacityError {
            namespace,
            limit: u64::MAX - 1,
            server_limit: u64::MAX - 1,
            client_limit: Some(u64::MAX),
            prefix_bytes: u64::MAX,
            terminal_bytes: u64::MAX,
            singleton_bytes: u64::MAX,
            cumulative_bytes: u64::MAX,
            residual_bytes: 0,
            terminal_framed_bytes: u64::MAX,
        };
        let capacity_tail = format!(
            "the native response reservation of 18446744073709551615 bytes (singleton 18446744073709551615, prefix 18446744073709551615, terminal 18446744073709551615) exceeds its 18446744073709551614 byte capacity for namespace {namespace:?}"
        );
        let capacity_expected = format!(
            "native producer operation failed: native response measurement failed: resource_exhausted: native response capacity cannot admit the candidate: {capacity_tail}"
        );
        let cases = cases.into_iter().map(|(cause, tail, bytes)| (ReportEncodingWork::failure(cause), format!("native producer operation failed: native response measurement failed: resource_exhausted: native report encoding cannot be admitted: {tail}"), bytes)).chain(std::iter::once((capacity.into(), capacity_expected, 451)));
        for (operation, expected, expected_bytes) in cases {
            assert_eq!(
                crate::ErrorCodes::code(&operation),
                connectrpc::ErrorCode::ResourceExhausted
            );
            let message = crate::ErrorCodes::public_diagnostic(&operation).to_string();
            assert_eq!(message, expected);
            assert_eq!(message.len(), expected_bytes);
            let native = operation
                .source()
                .unwrap()
                .downcast_ref::<precision_operations::NativeProducerError>()
                .unwrap();
            let precision_operations::NativeProducerError::ResponseMeasurement(boxed) = native
            else {
                panic!("expected original response measurement cause");
            };
            let measurement = boxed
                .downcast_ref::<crate::errors::NativeResponseMeasurementError>()
                .unwrap();
            let source = measurement.source().unwrap();
            if let Some(work) = source.downcast_ref::<NativeEncodingWorkError>() {
                if let NativeEncodingWorkError::CacheAllocation { slots, source } = work {
                    assert_eq!(*slots, usize::MAX);
                    assert!(
                        work.source()
                            .unwrap()
                            .is::<std::collections::TryReserveError>()
                    );
                    assert_eq!(
                        source.to_string(),
                        "memory allocation failed because the computed capacity exceeded the collection's maximum"
                    );
                } else {
                    assert!(work.source().is_none());
                }
            } else {
                let capacity = source
                    .downcast_ref::<super::super::error::NativeResponseCapacityError>()
                    .unwrap();
                assert_eq!(capacity.namespace, namespace);
                assert_eq!(capacity.limit, u64::MAX - 1);
                assert_eq!(capacity.cumulative_bytes, u64::MAX);
                assert_eq!(capacity.singleton_bytes, u64::MAX);
                assert_eq!(capacity.prefix_bytes, u64::MAX);
                assert_eq!(capacity.terminal_bytes, u64::MAX);
                assert!(source.source().is_none());
            }
            println!("measurement diagnostic reservation witness: bytes={expected_bytes}");
            let host = precision_pass_host::PassHost::builder()
                .bounds(precision_resource_bounds::ResourceBounds::default())
                .selection(precision_pass_host::PassSelection::normal())
                .record(std::sync::Arc::new(CleanupRecord(cleanup)))
                .build();
            let failure = host
                .run_with(&pass, precision_pass_host::PassTrigger::Requested, |_| {
                    Err::<std::ops::ControlFlow<()>, _>(precision_pass_host::PassStop::failed(
                        operation,
                    ))
                })
                .unwrap_err();
            assert_eq!(failure.record_clear_failure().is_some(), cleanup);
            let operation = precision_operations::OperationError::from(failure);
            assert_eq!(
                crate::ErrorCodes::code(&operation),
                connectrpc::ErrorCode::ResourceExhausted
            );
            let message = crate::ErrorCodes::public_diagnostic(&operation).to_string();
            let cleanup_text = if cleanup {
                "; crash-note cleanup failed: the in-flight record could not be cleared"
            } else {
                ""
            };
            let expected = format!(
                "built-in pass recursive-static-analysis failed: stopped: the pass failed{cleanup_text}: built-in pass recursive-static-analysis failed: stopped: the pass failed{cleanup_text}: stopped: the pass failed: the pass failed: {expected}"
            );
            assert_eq!(message, expected);
            let prefix_bytes = if cleanup { 331 } else { 191 };
            assert_eq!(message.len(), expected_bytes + prefix_bytes);
            assert!(!message.contains("private cleanup cause"));
            assert!(message.is_ascii());
            assert!(
                !message
                    .bytes()
                    .any(|byte| matches!(byte, b'"' | b'\\' | 0..=31))
            );
            assert!(message.len() <= super::super::recompute_capacity::NativeRecomputeCapacity::CANDIDATE_MESSAGE_BYTES);
            if cleanup && expected_bytes == 451 {
                assert_eq!(message.len(), super::super::recompute_capacity::NativeRecomputeCapacity::CANDIDATE_MESSAGE_BYTES);
            }
            println!(
                "hosted measurement diagnostic reservation witness: cleanup={cleanup} bytes={}",
                message.len()
            );
        }
    }
}

#[test]
fn response_measurement_retains_only_its_typed_wrapper_and_original_cause() {
    let mut retained = None;
    let allocation = allocation_counter::measure(|| {
        retained = Some(ReportEncodingWork::failure(
            NativeEncodingWorkError::MessageSlots {
                current: usize::MAX,
            },
        ));
    });
    eprintln!(
        "measurement retained diagnostic allocations={} bytes={} peak={}",
        allocation.count_total, allocation.bytes_total, allocation.bytes_max
    );
    assert_eq!(
        allocation.count_total, 2,
        "one typed cause and its static-message wrapper"
    );
    assert_eq!(
        allocation.bytes_total,
        (size_of::<NativeEncodingWorkError>()
            + size_of::<crate::errors::NativeResponseMeasurementError>()) as u64
    );
    assert_eq!(allocation.bytes_max, allocation.bytes_total);
    let retained = retained.unwrap();
    assert_eq!(
        crate::ErrorCodes::code(&retained),
        connectrpc::ErrorCode::ResourceExhausted
    );
    assert_eq!(
        crate::ErrorCodes::public_diagnostic(&retained).to_string(),
        "native producer operation failed: native response measurement failed: resource_exhausted: native report encoding cannot be admitted: protobuf size-cache slot after 18446744073709551615 messages exceeds its counter"
    );
}

#[test]
fn original_sibling_refuses_diagnostic_bodies_before_the_codec_callback() {
    use super::super::{admission::NativeProjectionAdmission, test_support::bound};
    use crate::errors::NativeResponseMeasurementError;
    use crate::mapping::response::ResponseEncoding;
    use precision_operations::NativeProducerError;
    use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
    use std::cell::Cell;
    for codec in [
        connectrpc::CodecFormat::Proto,
        connectrpc::CodecFormat::Json,
    ] {
        let encoding = ResponseEncoding::new(codec);
        let required = 32
            + size_of::<ReportEncodingWork>()
            + size_of::<buffa::SizeCache>()
            + size_of::<Result<ReportEncodingWork, NativeEncodingWorkError>>()
            + size_of::<Vec<u32>>()
            + size_of::<Result<(), std::collections::TryReserveError>>()
            + size_of::<NativeEncodingWorkError>()
            + size_of::<NativeResponseMeasurementError>()
            + encoding.state_bytes();
        let bounds = ResourceBounds::builder()
            .pass_memory_bytes((required - 1) as u64)
            .build();
        let reached = Cell::new(false);
        let report = wire::AnalyzeStaticResponse::default();
        let error = NativeProjectionAdmission::with_budget(&bounds, |budget| {
            budget
                .charge_payload(32)
                .map_err(NativeProducerError::from)?;
            ReportEncodingWork::length(&report, encoding, budget)?;
            reached.set(true);
            Ok(())
        })
        .unwrap_err();
        assert!(!reached.get());
        assert_eq!(
            *bound(&error),
            ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit: (required - 1) as u64,
                attempted: required as u64
            }
        );
    }
}

#[test]
fn combined_work_is_atomic_and_alternatives_use_componentwise_maxima() {
    let original = ReportEncodingWork {
        message_slots: 3,
        json_scalar_bytes: 20,
        scalar_values: 1,
    };
    let alternative = ReportEncodingWork {
        message_slots: 5,
        json_scalar_bytes: 9,
        scalar_values: 3,
    };
    let maximum = original.maximum(alternative);
    assert_eq!(
        maximum,
        ReportEncodingWork {
            message_slots: 5,
            json_scalar_bytes: 20,
            scalar_values: 3
        }
    );
    let mut combined = original;
    combined.include(alternative).unwrap();
    assert_eq!(combined.without(original), Some(alternative));
    let before = combined;
    assert!(
        combined
            .include(ReportEncodingWork {
                message_slots: 0,
                json_scalar_bytes: usize::MAX,
                scalar_values: 0
            })
            .is_err()
    );
    assert_eq!(combined, before);
    assert_eq!(original.without(alternative), None);
}

#[test]
fn scalar_count_overflow_preserves_the_counter_before_returning_its_typed_cause() {
    let mut work = ReportEncodingWork {
        scalar_values: usize::MAX,
        ..Default::default()
    };
    let before = work;
    assert!(matches!(
        work.unsigned(1, &mut || Ok(())),
        Err(NativeEncodingWorkError::ScalarValues {
            current: usize::MAX,
            additional: 1
        })
    ));
    assert_eq!(work, before);
}
