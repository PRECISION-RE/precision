use super::super::admission::NativeProjectionAdmission;
use super::super::reply_encoding::NativeReplyEncoding;
use super::super::report_encoding_work::ReportEncodingWork;
use super::*;
use crate::mapping::response::EncodedResponse;
use crate::mapping::response::ResponseEncoding;
use connectrpc::{CodecFormat, Encodable};
use precision_contract::precision::analysis::v1 as wire;
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

#[test]
fn prepared_output_freeze_and_transport_clones_keep_the_original_backing() {
    NativeProjectionAdmission::with_budget(&ResourceBounds::default(), |budget| {
        budget
            .charge_storage::<NativeReplyOutput>(0)
            .map_err(NativeProducerError::from)?;
        let mut output = NativeReplyOutput::default();
        let allocation = allocation_counter::measure(|| output.reserve(16_384, budget).unwrap());
        eprintln!(
            "prepared shared output count={} bytes={} peak={}",
            allocation.count_total, allocation.bytes_total, allocation.bytes_max
        );
        let preparation = allocation;
        assert_eq!(output.as_mut_slice().len(), 16_384);
        let pointer = output.as_mut_slice().as_ptr();
        output.as_mut_slice()[..128].fill(b'x');
        let allocation = allocation_counter::measure(|| {
            let bytes = output.finish(128);
            assert_eq!(bytes.as_ptr(), pointer);
            assert_eq!(bytes.len(), 128);
            let carrier = EncodedResponse::<wire::RecomputeSelectedAnalysisResponse>::new(
                bytes,
                ResponseEncoding::new(CodecFormat::Proto),
            );
            let first = carrier.encode(CodecFormat::Proto).unwrap();
            let second = carrier.encode(CodecFormat::Proto).unwrap();
            assert_eq!(first.as_ptr(), pointer);
            assert_eq!(second.as_ptr(), pointer);
            assert_eq!(first.as_ref(), &[b'x'; 128]);
        });
        assert_eq!(allocation.count_total, 0);
        assert_eq!(allocation.bytes_total, 0);
        assert_eq!(preparation.count_total, 2);
        assert!(preparation.bytes_total <= 16_384 + COLLECTION_OVERHEAD_BYTES as u64);
        Ok(())
    })
    .unwrap();
}

#[test]
fn original_sibling_refuses_output_before_allocation_and_allows_exact_admission() {
    let bytes = 16_384;
    let required = 32
        + size_of::<NativeReplyOutput>()
        + COLLECTION_OVERHEAD_BYTES
        + NativeReplyOutput::FRAME_BYTES
        + COLLECTION_OVERHEAD_BYTES
        + bytes;
    for limit in [required - 1, required] {
        let bounds = ResourceBounds::builder()
            .pass_memory_bytes(limit as u64)
            .build();
        let (_owner, context) = NativeProjectionAdmission::owned_context(
            &bounds,
            std::sync::Arc::new(precision_clock::SystemClock),
        );
        let mut budget = PassBudget::new(&context);
        budget.charge_payload(32).unwrap();
        budget.charge_storage::<NativeReplyOutput>(0).unwrap();
        let mut output = NativeReplyOutput::default();
        let mut result = None;
        let allocation = allocation_counter::measure(|| {
            result = Some(output.reserve(bytes as u64, &mut budget));
        });
        if limit < required {
            let cause = crate::ErrorCodes::of(result.unwrap().unwrap_err());
            assert_eq!(
                *super::super::test_support::bound(&cause),
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory,
                    limit: limit as u64,
                    attempted: required as u64,
                }
            );
            assert_eq!(allocation.count_total, 0);
            assert_eq!(output.as_mut_slice().len(), 0);
        } else {
            result.unwrap().unwrap();
            assert_eq!(output.as_mut_slice().len(), bytes);
            assert_eq!(allocation.count_total, 2);
        }
    }
}

#[test]
fn final_fixed_output_matches_real_codecs_after_original_exhaustion() {
    let report = wire::AnalyzeStaticResponse {
        producer: "original é\"\\\n".repeat(32),
        functions: vec![
            wire::StaticFunctionCandidate {
                entry: u64::MAX,
                ..Default::default()
            };
            100
        ],
        ..Default::default()
    };
    for codec in [CodecFormat::Proto, CodecFormat::Json] {
        let encoding = ResponseEncoding::new(codec);
        let expected = match codec {
            CodecFormat::Proto => connectrpc::codec::encode_proto(&report).unwrap(),
            CodecFormat::Json => connectrpc::codec::encode_json(&report).unwrap(),
            _ => panic!("a case this test does not drive"),
        };
        let bounds = ResourceBounds::default();
        let (_owner, context) = NativeProjectionAdmission::owned_context(
            &bounds,
            std::sync::Arc::new(precision_clock::SystemClock),
        );
        let mut budget = PassBudget::new(&context);
        budget.charge_storage::<NativeReplyOutput>(0).unwrap();
        budget.charge_storage::<NativeReplyEncoding>(0).unwrap();
        let work = ReportEncodingWork::of(&report, || budget.charge_entries(1)).unwrap();
        let mut encoding_state = NativeReplyEncoding::default();
        encoding_state
            .reserve_final(work, encoding, &mut budget)
            .unwrap();
        NativeReplyOutput::reserve_completion::<wire::RecomputeSelectedAnalysisResponse>(
            encoding,
            &mut budget,
        )
        .unwrap();
        let mut output = NativeReplyOutput::default();
        output.reserve(expected.len() as u64, &mut budget).unwrap();
        let failure = budget.charge_payload(usize::MAX).unwrap_err();
        let mut completed = None;
        let allocation = allocation_counter::measure(|| {
            let written = encoding_state
                .emit(
                    &report,
                    encoding,
                    output.as_mut_slice(),
                    expected.len() as u64,
                )
                .unwrap();
            assert_eq!(written, expected.len());
            completed = Some(output.finish(written));
        });
        assert_eq!(completed.unwrap(), expected);
        assert_eq!(
            allocation.count_total,
            if encoding.is_json() {
                work.scalar_values as u64
            } else {
                0
            }
        );
        assert_eq!(
            allocation.bytes_total,
            if encoding.is_json() {
                work.json_scalar_bytes as u64
            } else {
                0
            }
        );
        eprintln!(
            "fixed completion codec={codec:?} bytes={} count={} allocated={} peak={} original={failure:?}",
            expected.len(),
            allocation.count_total,
            allocation.bytes_total,
            allocation.bytes_max
        );
    }
}

#[test]
fn authoritative_fixed_protobuf_bound_refuses_before_any_sink_write() {
    let report = wire::AnalyzeStaticResponse {
        producer: "complete original body".repeat(128),
        ..Default::default()
    };
    let expected = connectrpc::codec::encode_proto(&report).unwrap();
    let mut output = vec![0xa5; expected.len() - 1];
    let mut cache = buffa::SizeCache::new();
    let failure = ResponseEncoding::new(CodecFormat::Proto)
        .encode_into(&report, &mut cache, &mut output)
        .unwrap_err();
    assert_eq!(failure.code, connectrpc::ErrorCode::Internal);
    assert!(
        matches!(std::error::Error::source(&failure).unwrap().downcast_ref::<buffa::EncodeError>(),
        Some(buffa::EncodeError::ExceedsBudget { len, max_bytes }) if *len as usize == expected.len() && *max_bytes as usize == expected.len() - 1)
    );
    assert!(output.iter().all(|byte| *byte == 0xa5));
}

#[test]
fn output_preparation_failures_keep_typed_causes_and_complete_terminal_capacity() {
    use std::error::Error;
    let allocation = Vec::<u8>::new().try_reserve(usize::MAX).unwrap_err();
    for cause in [
        NativeReplyOutputError::LengthOverflow { bytes: u64::MAX },
        NativeReplyOutputError::Allocation {
            bytes: usize::MAX,
            source: allocation,
        },
        NativeReplyOutputError::BufferNotUnique,
    ] {
        let internal = matches!(cause, NativeReplyOutputError::BufferNotUnique);
        let original = std::mem::discriminant(&cause);
        let operation = NativeReplyOutput::failure(cause);
        assert_eq!(
            crate::ErrorCodes::code(&operation),
            if internal {
                ErrorCode::Internal
            } else {
                ErrorCode::ResourceExhausted
            }
        );
        let diagnostic = crate::ErrorCodes::diagnostic(&operation).to_string();
        assert!(diagnostic.is_ascii());
        assert!(
            !diagnostic
                .bytes()
                .any(|byte| byte == b'"' || byte == b'\\' || byte.is_ascii_control())
        );
        assert!(
            diagnostic.len()
                <= super::super::recompute_capacity::NativeRecomputeCapacity::GLOBAL_MESSAGE_BYTES
        );
        eprintln!(
            "output preparation public bytes={} internal={internal}",
            diagnostic.len()
        );
        let retained = operation
            .source()
            .unwrap()
            .source()
            .unwrap()
            .source()
            .unwrap()
            .downcast_ref::<NativeReplyOutputError>()
            .unwrap();
        assert_eq!(std::mem::discriminant(retained), original);
        if matches!(retained, NativeReplyOutputError::Allocation { .. }) {
            assert!(
                retained
                    .source()
                    .unwrap()
                    .downcast_ref::<std::collections::TryReserveError>()
                    .is_some()
            );
        }
    }
}

#[test]
fn encoded_transport_carrier_refuses_a_different_authoritative_codec() {
    let body = EncodedResponse::<wire::RecomputeSelectedAnalysisResponse>::new(
        Bytes::from_static(b"original"),
        ResponseEncoding::new(CodecFormat::Proto),
    );
    let error = body.encode(CodecFormat::Json).unwrap_err();
    assert_eq!(error.code, ErrorCode::Internal);
    assert_eq!(
        body.encode(CodecFormat::Proto).unwrap().as_ref(),
        b"original"
    );
}

#[test]
fn replacement_output_keeps_the_old_backing_until_original_cumulative_admission() {
    let first = 64;
    let next = 128;
    let required = 32
        + size_of::<NativeReplyOutput>()
        + COLLECTION_OVERHEAD_BYTES
        + NativeReplyOutput::FRAME_BYTES * 2
        + COLLECTION_OVERHEAD_BYTES * 2
        + first
        + next;
    for limit in [required - 1, required] {
        let bounds = ResourceBounds::builder()
            .pass_memory_bytes(limit as u64)
            .build();
        let (_owner, context) = NativeProjectionAdmission::owned_context(
            &bounds,
            std::sync::Arc::new(precision_clock::SystemClock),
        );
        let mut budget = PassBudget::new(&context);
        budget.charge_payload(32).unwrap();
        budget.charge_storage::<NativeReplyOutput>(0).unwrap();
        let mut output = NativeReplyOutput::default();
        output.reserve(first as u64, &mut budget).unwrap();
        output.as_mut_slice().fill(0x77);
        let pointer = output.as_mut_slice().as_ptr();
        let mut result = None;
        let allocation = allocation_counter::measure(|| {
            result = Some(output.reserve(next as u64, &mut budget));
        });
        if limit < required {
            let cause = crate::ErrorCodes::of(result.unwrap().unwrap_err());
            assert_eq!(
                *super::super::test_support::bound(&cause),
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory,
                    limit: limit as u64,
                    attempted: required as u64,
                }
            );
            assert_eq!(allocation.count_total, 0);
            assert_eq!(output.as_mut_slice().as_ptr(), pointer);
            assert_eq!(output.as_mut_slice(), &[0x77; 64]);
        } else {
            result.unwrap().unwrap();
            assert_eq!(allocation.count_total, 2);
            assert_eq!(output.as_mut_slice(), &[0; 128]);
        }
    }
}
