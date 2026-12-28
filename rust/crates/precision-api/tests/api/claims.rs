//! Typed subject and owned retraction through validation, attribution and the Connect codecs.

use connectrpc::ErrorCode;
use precision_api::{ElementMapping, RawCall};
use precision_binary_model::{BitCount, FileOffset, InputIdentity, StageAddress, VirtualAddress};
use precision_claims::{ClaimStatus, DataTypeAssertion, Element, FactValue};
use precision_contract::precision::{annotation::v1 as wire, types::v1 as types};
use precision_types::TypeId;

use crate::support::{Harness, human, llm, survives};

fn retraction(subject: wire::SubjectRef, id: &str) -> wire::RetractClaimRequest {
    wire::RetractClaimRequest {
        subject: subject.into(),
        claim_id: id.to_owned(),
        ..wire::RetractClaimRequest::default()
    }
}

fn type_subject() -> Element {
    Element::Type {
        type_id: TypeId::from_digest([7; 32]),
    }
}

#[test]
fn generic_subject_references_preserve_both_address_stages_and_independent_types() {
    let input = InputIdentity::of_content(b"subject");
    for subject in [
        type_subject(),
        Element::new(input, StageAddress::FileImage(FileOffset::new(u64::MAX))),
        Element::new(
            input,
            StageAddress::RuntimeImage(VirtualAddress::new(u64::MAX)),
        ),
    ] {
        let reference = ElementMapping::subject_reference(subject);
        assert_eq!(ElementMapping::subject(&reference).unwrap(), subject);
        survives(&reference);
    }
    assert_eq!(
        ElementMapping::subject(&wire::SubjectRef::default())
            .unwrap_err()
            .code,
        ErrorCode::InvalidArgument
    );
    for type_id in [
        String::new(),
        "a".repeat(63),
        "A".repeat(64),
        "g".repeat(64),
    ] {
        let reference = wire::SubjectRef {
            subject: Some(wire::subject_ref::Subject::from(types::TypeRef {
                type_id,
                ..types::TypeRef::default()
            })),
            ..wire::SubjectRef::default()
        };
        assert_eq!(
            ElementMapping::subject(&reference).unwrap_err().code,
            ErrorCode::InvalidArgument
        );
    }
}

/// Status of the first claim on `subject`.
fn status(harness: &Harness, subject: Element) -> ClaimStatus {
    harness
        .api
        .operations()
        .claims(subject)
        .unwrap()
        .continue_value()
        .expect("test operation completed")[0]
        .status()
}

#[tokio::test]
async fn typed_retractions_retain_owned_claims_with_idempotent_receipts_and_durable_undo() {
    let harness = Harness::new();
    let who = human("cli", "alice");
    let input = harness.load_small_image(&who).await.parse().unwrap();
    for subject in [
        type_subject(),
        Element::new(input, StageAddress::FileImage(FileOffset::new(0x200))),
        Element::new(
            input,
            StageAddress::RuntimeImage(VirtualAddress::new(0x0040_1000)),
        ),
    ] {
        let decision = harness
            .api
            .operations()
            .decide_fact(
                subject,
                FactValue::DataType {
                    assertion: DataTypeAssertion::Size {
                        bits: BitCount::new(8),
                    },
                },
                &who,
            )
            .unwrap()
            .continue_value()
            .expect("test operation completed");
        let request = retraction(
            ElementMapping::subject_reference(subject),
            &decision.claim().unwrap().to_string(),
        );
        survives(&request);
        for other in [human("cli", "bob"), llm("cli", "alice", "exact-model")] {
            assert_eq!(
                harness
                    .annotation(&other)
                    .retract_claim(request.clone())
                    .await
                    .unwrap_err()
                    .code,
                ErrorCode::PermissionDenied
            );
        }
        let client = harness.annotation(&who);
        let response = client
            .retract_claim(request.clone())
            .await
            .unwrap()
            .into_owned();
        survives(&response);
        assert_eq!(response.receipt.claim_id, request.claim_id);
        assert!(response.receipt.sequence > decision.sequence().get());
        assert_eq!(
            client.retract_claim(request).await.unwrap().into_owned(),
            response
        );
        assert_eq!(status(&harness, subject), ClaimStatus::Retracted);
        client
            .undo(wire::UndoRequest {
                sequence: Some(response.receipt.sequence),
                ..wire::UndoRequest::default()
            })
            .await
            .unwrap();
        assert_eq!(status(&harness, subject), ClaimStatus::Active);
        client
            .redo(wire::RedoRequest {
                sequence: Some(response.receipt.sequence),
                ..wire::RedoRequest::default()
            })
            .await
            .unwrap();
        assert_eq!(status(&harness, subject), ClaimStatus::Retracted);
    }
}

#[tokio::test]
async fn malformed_retraction_subjects_and_identifiers_are_refused_before_domain_mutation() {
    let harness = Harness::new();
    let who = human("cli", "alice");
    let subject = ElementMapping::subject_reference(type_subject());
    let before = harness
        .api
        .operations()
        .project()
        .journal()
        .last_sequence()
        .unwrap();
    let mut invalid = vec![
        wire::RetractClaimRequest::default(),
        retraction(wire::SubjectRef::default(), &"0".repeat(64)),
    ];
    for id in [
        String::new(),
        "0".repeat(63),
        "A".repeat(64),
        "0".repeat(65),
    ] {
        invalid.push(retraction(subject.clone(), &id));
    }
    invalid.push(retraction(
        wire::SubjectRef {
            subject: Some(wire::subject_ref::Subject::from(types::TypeRef {
                type_id: "G".repeat(64),
                ..types::TypeRef::default()
            })),
            ..wire::SubjectRef::default()
        },
        &"0".repeat(64),
    ));
    for request in invalid {
        assert_eq!(
            harness
                .annotation(&who)
                .retract_claim(request)
                .await
                .unwrap_err()
                .code,
            ErrorCode::InvalidArgument
        );
    }
    assert_eq!(
        harness
            .annotation(&who)
            .retract_claim(retraction(subject, &"0".repeat(64)))
            .await
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
    assert_eq!(
        harness
            .api
            .operations()
            .project()
            .journal()
            .last_sequence()
            .unwrap(),
        before
    );
    assert_eq!(
        harness
            .api
            .operations()
            .claims(type_subject())
            .unwrap()
            .continue_value()
            .expect("test operation completed"),
        []
    );
}

#[tokio::test]
async fn protojson_retraction_uses_the_same_typed_subject_and_claim_identity() {
    let harness = Harness::new();
    let who = human("cli", "alice");
    let decision = harness
        .api
        .operations()
        .decide_fact(
            type_subject(),
            FactValue::DataType {
                assertion: DataTypeAssertion::Size {
                    bits: BitCount::new(8),
                },
            },
            &who,
        )
        .unwrap()
        .continue_value()
        .expect("test operation completed");
    let request = retraction(
        ElementMapping::subject_reference(type_subject()),
        &decision.claim().unwrap().to_string(),
    );
    let body = serde_json::to_string(&request).unwrap();
    let path = "/precision.annotation.v1.AnnotationService/RetractClaim";
    let first = RawCall::send(&harness.transport, &who, path, &body)
        .await
        .unwrap();
    let second = RawCall::send(&harness.transport, &who, path, &body)
        .await
        .unwrap();
    assert_eq!(first, second);
    let response: wire::RetractClaimResponse = serde_json::from_str(&first).unwrap();
    assert_eq!(response.receipt.claim_id, request.claim_id);
    assert_eq!(status(&harness, type_subject()), ClaimStatus::Retracted);
}
