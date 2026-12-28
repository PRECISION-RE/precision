use super::super::recompute_capacity::NativeRecomputeCapacity;
use crate::ErrorCodes;
use connectrpc::CodecFormat;
use precision_contract::precision::analysis::v1 as wire;
use precision_operations::OperationError;
use precision_resource_bounds::{ResourceBound, ResourceBoundError};

/// Independent generated encodings of the exclusive terminal reservation shapes.
pub(in crate::mapping::derived::native) fn encoded_terminal_maximum(
    empty: wire::RecomputeSelectedAnalysisResponse,
    server: u64,
    client: Option<u64>,
    codec: CodecFormat,
) -> u64 {
    let effective = client.unwrap_or(server).min(server);
    let ordinary = wire::RecomputeSelectedAnalysisResponse {
        stop: wire::NativeOperationRefusal {
            code: connectrpc::ErrorCode::FailedPrecondition
                .as_str()
                .to_owned(),
            message: "x".repeat(NativeRecomputeCapacity::GLOBAL_MESSAGE_BYTES),
            ..Default::default()
        }
        .into(),
        ..empty.clone()
    };
    let mut alternatives = vec![ordinary];
    if effective != u64::MAX {
        let bound: OperationError = ResourceBoundError::LimitReached {
            bound: ResourceBound::ApiResponseSize,
            limit: effective,
            attempted: u64::MAX,
        }
        .into();
        alternatives.push(wire::RecomputeSelectedAnalysisResponse {
            stop: wire::NativeOperationRefusal {
                code: ErrorCodes::code(&bound).as_str().to_owned(),
                message: ErrorCodes::public_message(&bound),
                response_capacity: wire::NativeResponseCapacityDetails {
                    namespace_id: "a".repeat(precision_binary_model::SHA256_HEX_CHARS),
                    server_limit_bytes: server,
                    client_limit_bytes: client,
                    effective_limit_bytes: effective,
                    committed_prefix_bytes: effective,
                    terminal_reservation_bytes: u64::MAX,
                    residual_bytes: effective,
                    singleton_reservation_bytes: u64::MAX,
                    cumulative_reservation_bytes: u64::MAX,
                    scope: wire::NativeResponseCapacityScope::Cumulative.into(),
                    phase: wire::NativeResponseCapacityPhase::GuaranteedOutcome.into(),
                    ..Default::default()
                }
                .into(),
                ..Default::default()
            }
            .into(),
            ..empty
        });
    }
    alternatives
        .into_iter()
        .map(|response| {
            let bytes = match codec {
                CodecFormat::Proto => connectrpc::codec::encode_proto(&response).unwrap(),
                CodecFormat::Json => connectrpc::codec::encode_json(&response).unwrap(),
                _ => panic!("the fixture enumerates protobuf and JSON"),
            };
            bytes.len() as u64
        })
        .max()
        .unwrap()
}
