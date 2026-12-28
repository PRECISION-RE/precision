//! Retained run attestations preserve registry, strict decimals and map conversion stages.
#![cfg(test)]
#![forbid(unsafe_code)]
use precision_decimal_integer::DecimalSourceError;
use precision_project_format::{EmissionMode, ModelSourceError, SourceDocument};
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{
    IntoEnumIterator, ResourceBound, ResourceBoundError, ResourceBounds, RunAttestation,
    RunAttestationMemberError,
};
use precision_wire_model::{
    CollectionSourceError, ModelProjectionError, ObjectModelError, Projection, SourceModel,
};
use std::convert::Infallible;
use std::num::IntErrorKind;
use std::ops::ControlFlow;

#[path = "support/pass_memory.rs"]
mod pass_memory;
#[path = "support/source_parity.rs"]
mod source_parity;

type AttestationFailure =
    ModelSourceError<ResourceBoundError, <RunAttestation as SourceModel>::Error, Infallible>;

/// An attestation of one member, which every ceiling test projects.
const ONE_MEMBER: &[u8] = br#"{"pass-memory":"1"}"#;

/// Least pass memory under which [`ONE_MEMBER`] parses and projects: the fixed cost of a projection, as measured.
const ONE_MEMBER_PASS_MEMORY: u64 = 5163;

/// Whether the pass memory of `bounds` admits the parse and the projection of [`ONE_MEMBER`].
fn projects_one_member(bounds: &ResourceBounds) -> bool {
    let memory = ScopedMemory::new(bounds);
    SourceDocument::parse(ONE_MEMBER, &memory).is_ok_and(|document| {
        matches!(
            document
                .with_model::<RunAttestation, Infallible>(&mut |_| Ok(ControlFlow::Continue(()))),
            Ok(Projection::Completed)
        )
    })
}

/// Refusal of the attestation in `bytes`, whose projection never reaches its consumer.
/// `None` when the ceiling does not admit the document itself.
fn attestation_failure(
    bytes: &[u8],
    memory: &ScopedMemory<'_, ResourceBounds>,
) -> Option<AttestationFailure> {
    let document = SourceDocument::parse(bytes, memory).ok()?;
    document
        .with_model::<RunAttestation, Infallible>(&mut |_| {
            panic!("refused attestation reached sink")
        })
        .err()
}

/// Whether `failure` refuses a pass memory limit written with `digits` characters and a leading zero.
fn is_noncanonical_limit(failure: Option<&AttestationFailure>, digits: usize) -> bool {
    matches!(
        failure,
        Some(ModelSourceError::Domain {
            source: ObjectModelError::Members(CollectionSourceError::Element {
                index: 0,
                source: RunAttestationMemberError::Limit {
                    bound: ResourceBound::PassMemory,
                    source: ModelProjectionError::Domain {
                        source: DecimalSourceError::NotCanonical { decoded_bytes }
                    }
                }
            })
        }) if *decoded_bytes == digits
    )
}

/// Whether `failure` refuses an unknown bound name of `bytes` decoded bytes.
fn is_unknown_name(failure: Option<&AttestationFailure>, bytes: usize) -> bool {
    matches!(
        failure,
        Some(ModelSourceError::Domain {
            source: ObjectModelError::Members(CollectionSourceError::Element {
                index: 0,
                source: RunAttestationMemberError::UnknownName { decoded_bytes }
            })
        }) if *decoded_bytes == bytes
    )
}

#[test]
fn complete_registry_and_duplicate_last_values_match_both_owned_modes() {
    let members: Vec<_> = ResourceBound::iter()
        .enumerate()
        .rev()
        .map(|(index, bound)| format!("\"{}\":\"{}\"", bound.name(), index))
        .collect();
    let full = format!("{{{}}}", members.join(","));
    for bytes in [
        b"{}".as_slice(),
        br#"{"pass-memory":"1","pass-memory":"2"}"#.as_slice(),
        br#"{"pass-\u006demory":"1","pass-memory":"18446744073709551615"}"#.as_slice(),
        full.as_bytes(),
    ] {
        source_parity::parity::<RunAttestation>(
            bytes,
            &[EmissionMode::Record, EmissionMode::Identity],
        );
    }
    let owned: RunAttestation =
        serde_json::from_slice(br#"{"pass-memory":"1","pass-memory":"2"}"#).unwrap();
    assert_eq!(
        owned
            .iter()
            .map(|(bound, limit)| (bound, limit.value()))
            .collect::<Vec<_>>(),
        [(ResourceBound::PassMemory, 2)]
    );
}

#[test]
fn ordinary_member_replay_stops_before_the_next_attestation_member() {
    use precision_wire_model::{WireNode, WireText};

    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document =
        SourceDocument::parse(br#"{"pass-memory":"1","recursion-depth":"2"}"#, &memory).unwrap();
    let mut members = 0;
    let projected = document
        .with_model::<RunAttestation, Infallible>(&mut |value| {
            Ok(value.visit_root(&mut |root| {
                let WireNode::Object(object) = root else {
                    panic!("attestation source must project an object")
                };
                object.visit_members(&mut |name, node| {
                    assert!(matches!(name, WireText::Utf8("pass-memory")));
                    assert!(matches!(node, WireNode::Text(_)));
                    members += 1;
                    ControlFlow::Break(())
                })
            }))
        })
        .unwrap();
    assert_eq!(projected, Projection::Stopped);
    assert_eq!(members, 1);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn every_discarded_map_value_is_validated_before_any_consumer() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for (bytes, canonical) in [
        (
            br#"{"pass-memory":"x","pass-memory":"2"}"#.as_slice(),
            false,
        ),
        (
            br#"{"pass-memory":"000","pass-memory":"2"}"#.as_slice(),
            true,
        ),
    ] {
        assert!(serde_json::from_slice::<RunAttestation>(bytes).is_err());
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        let mut effects = 0;
        let error = document
            .with_model::<RunAttestation, Infallible>(&mut |_| {
                effects += 1;
                Ok(ControlFlow::Continue(()))
            })
            .unwrap_err();
        assert_eq!(effects, 0);
        let ModelSourceError::Domain {
            source:
                ObjectModelError::Members(CollectionSourceError::Element {
                    index: 0,
                    source:
                        RunAttestationMemberError::Limit {
                            bound: ResourceBound::PassMemory,
                            source: ModelProjectionError::Domain { source },
                        },
                }),
        } = error
        else {
            panic!("first discarded value cause: {error:?}")
        };
        match (canonical, source) {
            (true, DecimalSourceError::NotCanonical { decoded_bytes: 3 }) => {}
            (
                false,
                DecimalSourceError::Integer {
                    target: "u64",
                    source,
                },
            ) => assert_eq!(source.kind(), &IntErrorKind::InvalidDigit),
            (_, source) => panic!("wrong decimal stage: {source:?}"),
        }
    }
}

#[test]
fn gigantic_escaped_zero_prefix_keeps_noncanonical_stage_without_text_ownership() {
    let zeros = |count| format!(r#"{{"pass-memory":"{}"}}"#, r"\u0030".repeat(count));
    // The ceiling is what two zeros need: a decoder that owned the digits would need more for more of them.
    let short = zeros(2);
    let ceiling = pass_memory::least_pass_memory(|bounds| {
        let memory = ScopedMemory::new(bounds);
        is_noncanonical_limit(attestation_failure(short.as_bytes(), &memory).as_ref(), 2)
    });
    let bytes = zeros(100_000);
    assert!(bytes.len() as u64 > ceiling);
    assert!(serde_json::from_slice::<RunAttestation>(bytes.as_bytes()).is_err());
    let bounds = ResourceBounds::builder().pass_memory_bytes(ceiling).build();
    let memory = ScopedMemory::new(&bounds);
    let mut failure = None;
    let measured = allocation_counter::measure(|| {
        failure = attestation_failure(bytes.as_bytes(), &memory);
    });
    eprintln!("escaped attestation failure: {failure:?}");
    assert!(
        is_noncanonical_limit(failure.as_ref(), 100_000),
        "{failure:?}"
    );
    assert!(
        measured.bytes_max <= ceiling,
        "requested/Layout peak {measured:?}"
    );
    assert_eq!(memory.retained_bytes(), 0);
    eprintln!(
        "attestation escaped decimal ceiling {ceiling} requested/Layout peak {} bytes",
        measured.bytes_max
    );
}

#[test]
fn the_fixed_cost_of_a_projection_does_not_grow() {
    // The other ceilings are measured from the account, so this figure alone sees a cost that grows for every input.
    let least = pass_memory::least_pass_memory(projects_one_member);
    assert!(
        least <= ONE_MEMBER_PASS_MEMORY,
        "the fixed cost of a projection grew to {least} bytes"
    );
}

#[test]
fn unknown_huge_name_and_callback_unwind_keep_bounded_state_and_fresh_reuse() {
    let named = |length| format!("{{\"{}\":\"1\"}}", "x".repeat(length));
    // The ceiling is what a one-byte name and a valid attestation need, the longer of the two.
    let short = named(1);
    let refusing = pass_memory::least_pass_memory(|bounds| {
        let memory = ScopedMemory::new(bounds);
        is_unknown_name(attestation_failure(short.as_bytes(), &memory).as_ref(), 1)
    });
    let projecting = pass_memory::least_pass_memory(projects_one_member);
    let ceiling = refusing.max(projecting);
    let unknown = named(200_000);
    assert!(unknown.len() as u64 > ceiling);
    let bounds = ResourceBounds::builder().pass_memory_bytes(ceiling).build();
    let memory = ScopedMemory::new(&bounds);
    let mut failure = None;
    let measured = allocation_counter::measure(|| {
        failure = attestation_failure(unknown.as_bytes(), &memory);
    });
    assert!(is_unknown_name(failure.as_ref(), 200_000), "{failure:?}");
    assert!(
        measured.bytes_max <= ceiling,
        "requested/Layout peak {measured:?}"
    );
    let document = SourceDocument::parse(ONE_MEMBER, &memory).unwrap();
    assert_eq!(
        document
            .with_model::<RunAttestation, Infallible>(&mut |_| Ok(ControlFlow::Break(())))
            .unwrap(),
        Projection::Stopped
    );
    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = document.with_model::<RunAttestation, Infallible>(&mut |_| {
            panic!("attestation callback unwind")
        });
    }));
    assert!(unwound.is_err());
    assert_eq!(memory.retained_bytes(), 0);
    assert_eq!(
        document
            .with_model::<RunAttestation, Infallible>(&mut |_| Ok(ControlFlow::Continue(())))
            .unwrap(),
        Projection::Completed
    );
    assert_eq!(memory.retained_bytes(), 0);
}
