//! Streaming resolution-decision source: the canonical decision projects its record; each refusal names its cause.

#![forbid(unsafe_code)]
#![expect(
    clippy::unwrap_used,
    reason = "the fixture values are valid by construction"
)]

use std::convert::Infallible;
use std::ops::ControlFlow;

use precision_binary_model::{StageAddress, VirtualAddress};
use precision_claims::{ClaimDecision, ClaimId, ConflictId, ConflictMember};
use precision_project_format::{
    ByteSink, EmissionMode, SourceDocument, emit_scoped, encode_record,
};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{Buffered, Projection, SourceModel};

#[path = "support/source_parity.rs"]
mod source_parity;
#[path = "support/source_reference.rs"]
mod source_reference;

fn conflict() -> ConflictId {
    "11".repeat(32).parse().unwrap()
}

fn claim(byte: u8) -> ClaimId {
    ClaimId::from_digest([byte; 32])
}

/// Projects the constructed value of `text` as `Declared` and returns its canonical record emission.
fn projected_record<Declared: SourceModel>(text: &[u8]) -> Result<Vec<u8>, String> {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(text, &memory).map_err(|error| format!("{error:?}"))?;
    let mut emitted = Vec::new();
    let outcome = document.with_model::<Declared, Infallible>(&mut |value| {
        let mut output = ByteSink::default();
        emit_scoped(value, EmissionMode::Record, &mut output).unwrap();
        emitted = output.into_bytes();
        Ok(ControlFlow::Continue(()))
    });
    assert_eq!(memory.retained_bytes(), 0);
    match outcome {
        Ok(Projection::Completed) => Ok(emitted),
        Ok(Projection::Stopped) => Err("projection stopped".to_owned()),
        Err(error) => Err(format!("{error:?}")),
    }
}

#[test]
fn a_canonical_decision_projects_the_record_of_the_decision_it_owns() {
    let decision = ClaimDecision::builder()
        .conflict(conflict())
        .predecessors(vec![claim(2), claim(1)])
        .build()
        .unwrap();
    let text = serde_json::to_string(&decision).unwrap();
    assert_eq!(
        projected_record::<ClaimDecision>(text.as_bytes()),
        Ok(encode_record(&decision).unwrap())
    );
}

#[test]
fn ordinary_decision_member_stop_prevents_later_members() {
    let decision = ClaimDecision::builder()
        .conflict(conflict())
        .predecessors(vec![claim(1)])
        .build()
        .unwrap();
    let text = serde_json::to_vec(&decision).unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(&text, &memory).unwrap();
    let mut members = 0;
    let projected = document
        .with_model::<ClaimDecision, Infallible>(&mut |value| {
            Ok(value.visit_root(&mut |root| {
                let precision_wire_model::WireNode::Object(object) = root else {
                    panic!("decision source must project an object")
                };
                object.visit_members(&mut |_, _| {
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
fn represented_decision_provider_stops_before_delivery_after_prior_failure() {
    let decision = ClaimDecision::builder()
        .conflict(conflict())
        .predecessors(vec![claim(1)])
        .build()
        .unwrap();
    let text = serde_json::to_vec(&decision).unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(&text, &memory).unwrap();
    let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
        let projected = document
            .with_model::<ClaimDecision, Infallible>(&mut |value| {
                Ok(value.visit_root(&mut |root| {
                    let precision_wire_model::WireNode::Object(object) = root else {
                        panic!("decision source must project an object")
                    };
                    object.visit_represented_members(&mut |_, provider| {
                        assert_eq!(capture.capture(), Ok(true));
                        assert_eq!(
                            provider.visit_root(&mut |_| panic!("value delivered after stop")),
                            ControlFlow::Break(())
                        );
                        ControlFlow::Break(())
                    })
                }))
            })
            .unwrap();
        assert_eq!(projected, Projection::Stopped);
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(
        matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source))
        if source.kind() == std::io::ErrorKind::Interrupted)
    );
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn a_decision_with_a_conflict_member_projects_the_record_of_the_decision_it_owns() {
    let decision = ClaimDecision::builder()
        .conflict(conflict())
        .member(ConflictMember::CallTarget {
            target: StageAddress::RuntimeImage(VirtualAddress::new(4096)),
        })
        .predecessors(vec![claim(1)])
        .build()
        .unwrap();
    let text = serde_json::to_string(&decision).unwrap();
    assert_eq!(
        projected_record::<ClaimDecision>(text.as_bytes()),
        Ok(encode_record(&decision).unwrap())
    );
}

#[test]
fn an_empty_predecessor_set_is_refused_as_the_owned_decision_refuses_it() {
    let text = format!(r#"{{"conflict":"{}","predecessors":[]}}"#, conflict());
    let refusal = projected_record::<ClaimDecision>(text.as_bytes()).unwrap_err();
    assert!(
        refusal.contains("EmptyPredecessors"),
        "an empty predecessor set is refused, got {refusal}"
    );
}

#[test]
fn predecessors_out_of_strict_order_are_refused_as_not_canonical() {
    let text = format!(
        r#"{{"conflict":"{}","predecessors":["{}","{}"]}}"#,
        conflict(),
        claim(2),
        claim(1)
    );
    let refusal = projected_record::<ClaimDecision>(text.as_bytes()).unwrap_err();
    assert!(
        refusal.contains("NotCanonical"),
        "out-of-order predecessors are refused, got {refusal}"
    );
}

#[test]
fn a_member_before_the_conflict_preserves_the_owned_decision() {
    let text = format!(
        r#"{{"member":{},"conflict":"{}","predecessors":["{}"]}}"#,
        serde_json::to_string(&ConflictMember::CallTarget {
            target: StageAddress::RuntimeImage(VirtualAddress::new(4096)),
        })
        .unwrap(),
        conflict(),
        claim(1)
    );
    let modes = [
        precision_project_format::EmissionMode::Record,
        precision_project_format::EmissionMode::Identity,
    ];
    source_parity::parity::<ClaimDecision>(text.as_bytes(), &modes);
    source_parity::parity_as::<Buffered<ClaimDecision>, ClaimDecision>(text.as_bytes(), &modes);
    source_parity::parity_as::<source_reference::Reference<ClaimDecision>, ClaimDecision>(
        text.as_bytes(),
        &modes,
    );
}

#[test]
fn an_undeclared_member_is_refused() {
    let text = format!(
        r#"{{"conflict":"{}","predecessors":["{}"],"extra":true}}"#,
        conflict(),
        claim(1)
    );
    let refusal = projected_record::<ClaimDecision>(text.as_bytes()).unwrap_err();
    assert!(
        refusal.contains("Unknown"),
        "an undeclared member is refused, got {refusal}"
    );
}

#[test]
fn a_repeated_predecessor_is_refused_as_not_canonical() {
    let text = format!(
        r#"{{"conflict":"{}","predecessors":["{}","{}"]}}"#,
        conflict(),
        claim(1),
        claim(1)
    );
    let refusal = projected_record::<ClaimDecision>(text.as_bytes()).unwrap_err();
    assert!(
        refusal.contains("NotCanonical"),
        "a repeated predecessor is refused, got {refusal}"
    );
}
