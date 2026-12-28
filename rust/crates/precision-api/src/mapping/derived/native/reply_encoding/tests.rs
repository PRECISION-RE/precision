use super::super::admission::NativeProjectionAdmission;
use super::*;
use precision_contract::precision::analysis::v1 as wire;
use precision_resource_bounds::ResourceBounds;

#[test]
fn final_codec_verification_uses_original_prepaid_work_after_exhaustion() {
    let report = wire::AnalyzeStaticResponse {
        functions: (0..100)
            .map(|_| wire::StaticFunctionCandidate {
                entry: u64::MAX,
                ..Default::default()
            })
            .collect(),
        producer: "original é\"\\\n".repeat(32),
        ..Default::default()
    };
    for codec in [
        connectrpc::CodecFormat::Proto,
        connectrpc::CodecFormat::Json,
    ] {
        let encoding = ResponseEncoding::new(codec);
        let expected = encoding.length(&report).unwrap();
        let bounds = ResourceBounds::default();
        let (_owner, context) = NativeProjectionAdmission::owned_context(
            &bounds,
            std::sync::Arc::new(precision_clock::SystemClock),
        );
        let mut original_budget = PassBudget::new(&context);
        let run = (|budget: &mut PassBudget<'_>| -> Result<(), OperationError> {
            budget
                .charge_payload(32)
                .map_err(NativeProducerError::from)?;
            let work = ReportEncodingWork::of(&report, || budget.charge_entries(1))
                .map_err(ReportEncodingWork::failure)?;
            assert!(work.message_slots >= 100);
            assert_eq!(work.scalar_values, 100);
            budget
                .charge_storage::<NativeReplyEncoding>(0)
                .map_err(NativeProducerError::from)?;
            let mut retained = NativeReplyEncoding::default();
            retained.reserve_traversals(work, encoding, 2, budget)?;
            NativeReplyEncoding::reserve_verification(encoding, budget)?;
            NativeReplyEncoding::reserve_verification(encoding, budget)?;
            let exhaustion = budget.charge_payload(usize::MAX).unwrap_err();
            let allocation = allocation_counter::measure(|| {
                retained.verify(&report, encoding, expected).unwrap();
                retained.verify(&report, encoding, expected).unwrap();
            });
            if encoding.is_json() {
                assert_eq!(allocation.count_total, (work.scalar_values * 2) as u64);
                assert_eq!(allocation.bytes_total, (work.json_scalar_bytes * 2) as u64);
            } else {
                assert_eq!(allocation.count_total, 0);
                assert_eq!(retained.cache.reserve(), work.message_slots);
            }
            eprintln!(
                "prepaid final codec json={} slots={} scalars={} bytes={} exhausted={exhaustion:?}",
                encoding.is_json(),
                work.message_slots,
                work.scalar_values,
                allocation.bytes_total
            );
            Ok(())
        })(&mut original_budget);
        run.unwrap();
    }
}

#[test]
fn final_encoded_overflow_is_a_typed_broken_admission_invariant() {
    let report = wire::AnalyzeStaticResponse {
        producer: "whole original reply".into(),
        ..Default::default()
    };
    for codec in [
        connectrpc::CodecFormat::Proto,
        connectrpc::CodecFormat::Json,
    ] {
        let encoding = ResponseEncoding::new(codec);
        let expected = encoding.length(&report).unwrap();
        NativeProjectionAdmission::with_budget(&ResourceBounds::default(), |budget| {
            let work = ReportEncodingWork::of(&report, || budget.charge_entries(1))
                .map_err(ReportEncodingWork::failure)?;
            budget.charge_storage::<NativeReplyEncoding>(0).map_err(NativeProducerError::from)?;
            let mut retained = NativeReplyEncoding::default();
            retained.reserve_traversals(work, encoding, 1, budget)?;
            NativeReplyEncoding::reserve_verification(encoding, budget)?;
            let invariant = retained.verify(&report, encoding, expected - 1).unwrap_err();
            assert_eq!(invariant.code, connectrpc::ErrorCode::Internal);
            assert!(matches!(std::error::Error::source(&invariant).unwrap().downcast_ref::<NativeProjectionError>(), Some(NativeProjectionError::ResponseExceedsReservation { reserved, actual }) if *reserved == expected - 1 && *actual == expected));
            Ok(())
        }).unwrap();
    }
}

#[test]
fn original_sibling_refuses_completion_payload_before_any_final_effect() {
    let report = wire::AnalyzeStaticResponse {
        functions: vec![
            wire::StaticFunctionCandidate {
                entry: u64::MAX,
                ..Default::default()
            };
            100
        ],
        ..Default::default()
    };
    let work = ReportEncodingWork::of(&report, || Ok(())).unwrap();
    for codec in [
        connectrpc::CodecFormat::Proto,
        connectrpc::CodecFormat::Json,
    ] {
        let encoding = ResponseEncoding::new(codec);
        let frame = size_of::<ReportEncodingWork>() * 2
            + size_of::<usize>() * 3
            + size_of::<Vec<u32>>()
            + size_of::<Result<(), std::collections::TryReserveError>>()
            + size_of::<NativeEncodingWorkError>()
            + size_of::<crate::errors::NativeResponseMeasurementError>();
        let payload = if encoding.is_json() {
            JsonItemChecks::STATE_BYTES + work.json_scalar_bytes
        } else {
            work.message_slots * size_of::<u32>()
        };
        let required = 32
            + size_of::<NativeReplyEncoding>()
            + precision_pass_host::COLLECTION_OVERHEAD_BYTES
            + frame
            + payload;
        let bounds = ResourceBounds::builder()
            .pass_memory_bytes((required - 1) as u64)
            .build();
        let (_owner, context) = NativeProjectionAdmission::owned_context(
            &bounds,
            std::sync::Arc::new(precision_clock::SystemClock),
        );
        let mut budget = PassBudget::new(&context);
        budget.charge_payload(32).unwrap();
        budget.charge_storage::<NativeReplyEncoding>(0).unwrap();
        let mut retained = NativeReplyEncoding::default();
        let mut reached_effect = false;
        let result = retained
            .reserve_recompute(work, encoding, &mut budget)
            .map(|()| {
                reached_effect = true;
            });
        assert!(!reached_effect);
        assert_eq!(retained.cache_slots, 0);
        let error = crate::ErrorCodes::of(result.unwrap_err());
        assert_eq!(
            super::super::test_support::bound(&error),
            &precision_resource_bounds::ResourceBoundError::LimitReached {
                bound: precision_resource_bounds::ResourceBound::PassMemory,
                limit: (required - 1) as u64,
                attempted: required as u64,
            }
        );
    }
}

#[test]
fn original_entry_refusal_precedes_completion_cache_and_effects() {
    let report = wire::AnalyzeStaticResponse {
        functions: vec![wire::StaticFunctionCandidate::default(); 100],
        ..Default::default()
    };
    let work = ReportEncodingWork::of(&report, || Ok(())).unwrap();
    let bounds = ResourceBounds::builder().entry_count(1).build();
    let (_owner, context) = NativeProjectionAdmission::owned_context(
        &bounds,
        std::sync::Arc::new(precision_clock::SystemClock),
    );
    let mut budget = PassBudget::new(&context);
    budget.charge_entries(1).unwrap();
    budget.charge_storage::<NativeReplyEncoding>(0).unwrap();
    let mut retained = NativeReplyEncoding::default();
    let error = retained
        .reserve_recompute(
            work,
            ResponseEncoding::new(connectrpc::CodecFormat::Proto),
            &mut budget,
        )
        .unwrap_err();
    assert_eq!(retained.cache_slots, 0);
    let error = crate::ErrorCodes::of(error);
    assert_eq!(
        super::super::test_support::bound(&error),
        &precision_resource_bounds::ResourceBoundError::LimitReached {
            bound: precision_resource_bounds::ResourceBound::EntryCount,
            limit: 1,
            attempted: 101,
        }
    );
}
