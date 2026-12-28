use super::super::test_support::{
    encoded_terminal_maximum, initiating_attribution, initiating_response,
};
use super::*;
use connectrpc::{CodecFormat, Encodable};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use std::sync::Arc;

#[test]
fn initialization_accepts_the_exact_terminal_envelope_and_refuses_one_byte_less() {
    const MEMORY_BYTES: u64 = 16_384;
    for codec in [CodecFormat::Proto, CodecFormat::Json] {
        for client_limited in [false, true] {
            let limits = |capacity| {
                if client_limited {
                    (
                        ResourceBounds::default().limit(ResourceBound::ApiResponseSize),
                        Some(capacity),
                    )
                } else {
                    (capacity, None)
                }
            };
            let mut exact = 1;
            loop {
                let (server, client) = limits(exact);
                let encoded =
                    encoded_terminal_maximum(initiating_response(), server, client, codec);
                if encoded == exact {
                    break;
                }
                assert!(
                    encoded > exact,
                    "fixture threshold grows monotonically to its encoded size"
                );
                exact = encoded;
            }
            for capacity in [exact - 1, exact] {
                let (server, client) = limits(capacity);
                assert_eq!(
                    encoded_terminal_maximum(initiating_response(), server, client, codec),
                    exact
                );
                let bounds = ResourceBounds::builder()
                    .api_response_size_bytes(server)
                    .pass_memory_bytes(MEMORY_BYTES)
                    .build();
                let (owner, context) = NativeProjectionAdmission::owned_context(
                    &bounds,
                    Arc::new(precision_clock::SystemClock),
                );
                let mut budget = PassBudget::new(&context);
                let caller = initiating_attribution();
                let mut projection = NativeRecomputeProjection::builder()
                    .initiated_by(&caller)
                    .encoding(ResponseEncoding::new(codec))
                    .capacity(capacity)
                    .server_capacity(server)
                    .maybe_client_capacity(client)
                    .build();
                let initialized = projection.initialize(&mut budget);
                if capacity < exact {
                    let refusal = ErrorCodes::of(initialized.unwrap_err());
                    assert!(
                        matches!(super::super::test_support::bound(&refusal), ResourceBoundError::LimitReached {
                        bound: ResourceBound::ApiResponseSize, limit, attempted,
                    } if *limit == capacity && *attempted == exact)
                    );
                    assert!(projection.response.is_none());
                    assert!(projection.global.is_none());
                    assert!(projection.measure.is_none());
                    assert!(projection.items.is_empty());
                    continue;
                }
                initialized.unwrap();
                assert!(projection.response.is_some());
                assert!(projection.global.is_some());
                assert!(projection.items.is_empty());
                while budget.charge_payload(1).is_ok() {}
                let batch = ProjectedRecomputeBatch {
                    outcomes: Ok(Vec::new()),
                    projections: Vec::new(),
                };
                let completed = projection
                    .complete(batch, &mut budget, &owner, None)
                    .unwrap();
                let bytes = completed.encode(codec).unwrap();
                let expected = match codec {
                    CodecFormat::Proto => {
                        connectrpc::codec::encode_proto(&initiating_response()).unwrap()
                    }
                    CodecFormat::Json => {
                        connectrpc::codec::encode_json(&initiating_response()).unwrap()
                    }
                    _ => panic!("a case this test does not drive"),
                };
                assert_eq!(bytes.as_ref(), expected);
                assert!(bytes.len() as u64 <= capacity);
                assert!(budget.charge_payload(1).is_err());
            }
            println!(
                "initialization boundary codec={codec:?} client={client_limited} exact={exact}"
            );
        }
    }
}
