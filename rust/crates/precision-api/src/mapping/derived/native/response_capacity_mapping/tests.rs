use super::*;
use crate::mapping::derived::native::admission::{
    NativeProjectionAdmission, NativeRefusalReservation,
};
use crate::mapping::derived::native::{
    NativeAnalysisMapping, recompute_capacity::NativeRecomputeCapacity,
};
use precision_binary_model::InputIdentity;
use precision_claims::NamespaceId;
use precision_pass_host::PassBudget;
use precision_resource_bounds::ResourceBounds;
use std::sync::Arc;

#[test]
fn capacity_details_preserve_every_fact_and_both_scopes_in_owned_status_and_borrowed_encoding() {
    for singleton in [true, false] {
        for client in [None, Some(900)] {
            let namespace = NamespaceId::new(InputIdentity::of_content(b"capacity details"));
            let limit = client.unwrap_or(1000);
            let singleton_bytes = if singleton { limit + 1 } else { limit - 1 };
            let cause: OperationError = NativeResponseCapacityError {
                namespace,
                limit,
                server_limit: 1000,
                client_limit: client,
                prefix_bytes: 100,
                terminal_bytes: 20,
                terminal_framed_bytes: 30,
                residual_bytes: limit - 130,
                singleton_bytes,
                cumulative_bytes: limit + 100,
            }
            .into();
            let expected_details = wire::NativeResponseCapacityDetails {
                namespace_id: namespace.identity().to_string(),
                server_limit_bytes: 1000,
                client_limit_bytes: client,
                effective_limit_bytes: limit,
                committed_prefix_bytes: 100,
                terminal_reservation_bytes: 30,
                residual_bytes: limit - 130,
                singleton_reservation_bytes: singleton_bytes,
                cumulative_reservation_bytes: limit + 100,
                scope: if singleton {
                    wire::NativeResponseCapacityScope::Singleton
                } else {
                    wire::NativeResponseCapacityScope::Cumulative
                }
                .into(),
                phase: wire::NativeResponseCapacityPhase::CandidateSuccess.into(),
                ..Default::default()
            };
            let expected = wire::NativeOperationRefusal {
                code: crate::ErrorCodes::code(&cause).as_str().to_owned(),
                message: crate::ErrorCodes::public_message(&cause),
                response_capacity: expected_details.into(),
                ..Default::default()
            };
            assert_eq!(NativeAnalysisMapping::refusal(&cause), expected);
            let bounds = ResourceBounds::builder().pass_memory_bytes(16_384).build();
            let (owner, context) = NativeProjectionAdmission::owned_context(
                &bounds,
                Arc::new(precision_clock::SystemClock),
            );
            let mut budget = PassBudget::new(&context);
            let prepared = NativeRefusalReservation::reserve_candidate(
                namespace,
                &mut budget,
                NativeRecomputeCapacity::CANDIDATE_MESSAGE_BYTES as u64,
            )
            .unwrap()
            .prepare(&cause)
            .unwrap();
            let allocation = allocation_counter::measure(|| {
                prepared
                    .with_view(&mut budget, |view, _| {
                        assert!(view.response_capacity.is_set());
                    })
                    .unwrap();
            });
            assert_eq!(allocation.count_total, 1);
            assert_eq!(
                allocation.bytes_total,
                size_of::<wire::NativeResponseCapacityDetailsView<'_>>() as u64
            );
            prepared
                .with_view(&mut budget, |view, _| {
                    assert_eq!(
                        buffa::ViewEncode::try_encode_to_vec(&view).unwrap(),
                        connectrpc::codec::encode_proto(&expected).unwrap()
                    );
                    assert_eq!(
                        connectrpc::codec::encode_json(&view).unwrap(),
                        connectrpc::codec::encode_json(&expected).unwrap()
                    );
                })
                .unwrap();
            while budget.charge_payload(1).is_ok() {}
            assert_eq!(prepared.complete(&owner).unwrap(), expected);
            assert!(budget.charge_payload(1).is_err());
        }
    }
}

#[test]
fn capacity_work_matches_actual_generated_slots_and_cumulative_scalar_allocations() {
    use crate::mapping::ResponseEncoding;
    use buffa::ViewEncode;
    for value in [0, 9, 10, 127, 128, 16_383, 16_384, u64::MAX] {
        for client in [None, Some(0), Some(value)] {
            for scope in [
                wire::NativeResponseCapacityScope::Singleton,
                wire::NativeResponseCapacityScope::Cumulative,
            ] {
                for phase in [
                    wire::NativeResponseCapacityPhase::CandidateSuccess,
                    wire::NativeResponseCapacityPhase::GuaranteedOutcome,
                ] {
                    let details = wire::NativeResponseCapacityDetails {
                        namespace_id: "a".repeat(64),
                        server_limit_bytes: value,
                        client_limit_bytes: client,
                        effective_limit_bytes: value,
                        committed_prefix_bytes: value,
                        terminal_reservation_bytes: value,
                        residual_bytes: value,
                        singleton_reservation_bytes: value,
                        cumulative_reservation_bytes: value,
                        scope: scope.into(),
                        phase: phase.into(),
                        ..Default::default()
                    };
                    let view = wire::NativeOperationRefusalView {
                        code: "resource_exhausted",
                        message: "complete refusal",
                        response_capacity: NativeResponseCapacityMapping::view(&details).into(),
                        ..Default::default()
                    };
                    let work = NativeResponseCapacityMapping::work(
                        view.response_capacity.as_option().unwrap(),
                        &mut || Ok(()),
                    )
                    .unwrap();
                    let mut cache = buffa::SizeCache::new();
                    buffa::checked_encode_size(view.compute_size(&mut cache)).unwrap();
                    assert_eq!(cache.reserve(), work.message_slots);
                    let allocation = allocation_counter::measure(|| {
                        ResponseEncoding::new(connectrpc::CodecFormat::Json)
                            .view_length(&view, &mut cache)
                            .unwrap();
                    });
                    assert_eq!(allocation.count_total, work.scalar_values as u64);
                    assert_eq!(allocation.bytes_total, work.json_scalar_bytes as u64);
                    let owned = wire::NativeOperationRefusal {
                        code: view.code.to_owned(),
                        message: view.message.to_owned(),
                        response_capacity: details.clone().into(),
                        ..Default::default()
                    };
                    assert_eq!(
                        view.try_encode_to_vec().unwrap(),
                        connectrpc::codec::encode_proto(&owned).unwrap()
                    );
                    assert_eq!(
                        connectrpc::codec::encode_json(&view).unwrap(),
                        connectrpc::codec::encode_json(&owned).unwrap()
                    );
                }
            }
        }
    }
}

#[test]
fn original_memory_refuses_the_nested_view_before_callback_or_encoding() {
    use precision_resource_bounds::{ResourceBound, ResourceBoundError};
    let details: buffa::MessageField<_, buffa::Inline<_>> = wire::NativeResponseCapacityDetails {
        namespace_id: "a".repeat(64),
        ..Default::default()
    }
    .into();
    let needed = size_of::<wire::NativeResponseCapacityDetailsView<'_>>() as u64;
    let bounds = ResourceBounds::builder()
        .pass_memory_bytes(needed - 1)
        .build();
    let (_owner, context) =
        NativeProjectionAdmission::owned_context(&bounds, Arc::new(precision_clock::SystemClock));
    let mut budget = PassBudget::new(&context);
    let mut reached = false;
    let refused = NativeResponseCapacityMapping::with_refusal_view(
        "resource_exhausted",
        "complete",
        &details,
        &mut budget,
        |_, _| reached = true,
    )
    .unwrap_err();
    assert!(!reached);
    let public = crate::ErrorCodes::of(refused);
    assert!(
        matches!(crate::mapping::derived::native::test_support::bound(&public), ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit, attempted } if *limit == needed - 1 && *attempted == needed)
    );
}
