//! A streamed claim content refuses a dependency list that is not strictly increasing, after its owned validity.
#![cfg(test)]
#![forbid(unsafe_code)]

use std::collections::BTreeSet;
use std::convert::Infallible;
use std::error::Error;
use std::ops::ControlFlow;

use precision_attribution::{AttributionRecord, AuthorName, ClientName, TrackingLevel};
use precision_binary_model::{ImageStage, InputIdentity, StageAddress, VirtualAddress};
use precision_bounded_text::TextKind;
use precision_claims::{
    ClaimContent, ClaimDecision, ClaimDecisionError, ClaimError, ClaimId, CommentKind, CommentText,
    Element, EvidenceClass, FactKey, FactKind, FactValue, ImageAnchor, NameRole, Producer,
    ProducerName, ProducerVersion, SourceClass, SymbolName,
};
use precision_project_format::{
    ByteSink, EmissionMode, ModelSourceError, SourceDocument, SourceError, emit_scoped,
    encode_record,
};
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{
    ResourceAdmission, ResourceBound, ResourceBoundError, ResourceBounds,
};
use precision_wire_model::{Buffered, Projection, SourceModel};

#[path = "support/source_workspace.rs"]
mod bounded_source;
#[path = "support/content_fields.rs"]
mod content_fields;
#[path = "../../precision-claims/tests/fact_fixtures/data_type_assertions.rs"]
mod data_type_assertions;
#[path = "../../precision-claims/tests/fact_fixtures/mod.rs"]
mod fact_fixtures;
#[path = "support/pass_memory.rs"]
mod pass_memory;
#[path = "support/recording_admission.rs"]
mod recording_admission;
#[path = "support/source_delivery.rs"]
mod source_delivery;
#[path = "support/source_domain.rs"]
mod source_domain;
#[path = "support/source_parity.rs"]
mod source_parity;
#[path = "support/source_reference.rs"]
mod source_reference;

fn element(address: u64) -> Element {
    Element::new(
        InputIdentity::of_content(b"image"),
        StageAddress::RuntimeImage(VirtualAddress::new(address)),
    )
}

fn key(address: u64) -> FactKey {
    FactKey::builder()
        .element(element(address))
        .kind(FactKind::Name)
        .build()
}

fn owned(dependencies: Vec<FactKey>) -> ClaimContent {
    owned_within(&ResourceBounds::default(), dependencies).unwrap()
}

/// The serialized claim with its dependency array replaced by `dependencies`.
fn text_with(dependencies: &[FactKey]) -> Vec<u8> {
    let mut value = serde_json::to_value(owned(Vec::new())).unwrap();
    value.as_object_mut().unwrap().insert(
        "dependencies".to_owned(),
        serde_json::to_value(dependencies).unwrap(),
    );
    serde_json::to_vec(&value).unwrap()
}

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
fn strictly_increasing_dependencies_stream_to_the_owned_record() {
    let (low, high) = (key(1), key(2));
    let owned_claim = owned(vec![low, high]);
    assert_eq!(
        projected_record::<ClaimContent>(&text_with(&[low, high])),
        Ok(encode_record(&owned_claim).unwrap())
    );
}

#[test]
fn canonical_dependencies_admit_their_validation_state_on_the_original_account() {
    use precision_wire_model::{CanonicalSequence, CanonicalSequenceError, ScratchGrant};

    let bytes = text_with(&[key(1), key(2)]);
    let bounds = ResourceBounds::default();
    let admission = recording_admission::RecordingAdmission::new(&bounds);
    let memory = ScopedMemory::new(&admission);
    let sibling = memory.reserve(32).unwrap();
    let document = SourceDocument::parse(&bytes, &memory).unwrap();
    assert_eq!(
        document
            .with_model::<ClaimContent, Infallible>(&mut |_| { Ok(ControlFlow::Continue(())) })
            .unwrap(),
        Projection::Completed
    );
    let state =
        std::mem::size_of::<CanonicalSequence<FactKey>>() + std::mem::size_of::<ScratchGrant<'_>>();
    assert!(
        admission.reserved(state as u64),
        "dependency order requires {state} admitted bytes"
    );
    assert!(admission.peak() >= state as u64 + 32);
    let retained_result = std::mem::size_of::<usize>()
        + std::mem::size_of::<Option<CanonicalSequenceError>>()
        + std::mem::size_of::<ScratchGrant<'_>>();
    assert!(admission.reserved(retained_result as u64));
    assert!(admission.reserved_over(state as u64, retained_result as u64 + 32));
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn dependencies_out_of_order_are_refused_as_not_canonical() {
    let (low, high) = (key(1), key(2));
    assert_dependency_order_refusal(&text_with(&[high, low]));
}

#[test]
fn repeated_dependencies_are_refused_as_not_canonical() {
    let low = key(1);
    assert_dependency_order_refusal(&text_with(&[low, low]));
}

fn assert_dependency_order_refusal(bytes: &[u8]) {
    type ContentError = <ClaimContent as SourceModel>::Error;
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(bytes, &memory).unwrap();
    let error = document
        .with_model::<ClaimContent, Infallible>(&mut |_| {
            panic!("noncanonical dependencies reached the consumer")
        })
        .unwrap_err();
    assert!(
        matches!(
            error,
            ModelSourceError::Domain {
                source: ContentError::NotCanonical(
                    precision_wire_model::CanonicalSequenceError::NotCanonical { position: 1 }
                ),
            }
        ),
        "{error:?}"
    );
    assert_eq!(memory.retained_bytes(), 0);
}

/// The owned claim built under `bounds`, refused or admitted by its own entry policy.
fn owned_within(
    bounds: &ResourceBounds,
    dependencies: Vec<FactKey>,
) -> Result<ClaimContent, ClaimError> {
    owned_value(
        bounds,
        FactValue::Name {
            name: SymbolName::new("main").unwrap(),
            role: NameRole::Primary,
        },
        dependencies,
    )
}

fn owned_value(
    bounds: &ResourceBounds,
    value: FactValue,
    dependencies: Vec<FactKey>,
) -> Result<ClaimContent, ClaimError> {
    owned_value_at(bounds, value, dependencies, element(0x1000))
}

fn owned_value_at(
    bounds: &ResourceBounds,
    value: FactValue,
    dependencies: Vec<FactKey>,
    subject: Element,
) -> Result<ClaimContent, ClaimError> {
    let record = AttributionRecord::builder()
        .client(ClientName::new("cli").unwrap())
        .author(AuthorName::new("author").unwrap())
        .build();
    ClaimContent::builder()
        .bounds(bounds)
        .element(subject)
        .value(value)
        .source(SourceClass::DebugInformation)
        .producer(
            Producer::builder()
                .name(ProducerName::new("pdb-import").unwrap())
                .version(ProducerVersion::new("1.0.0").unwrap())
                .build(),
        )
        .attribution(TrackingLevel::Complete.project(&record))
        .evidence(EvidenceClass::Exact)
        .dependencies(dependencies)
        .build()
}

#[test]
fn every_content_value_kind_matches_the_complete_owned_codecs() {
    let values = fact_fixtures::values().unwrap();
    assert_eq!(
        values.iter().map(FactValue::kind).collect::<BTreeSet<_>>(),
        FactKind::ALL.into_iter().collect()
    );
    for value in values {
        let content =
            owned_value_at(&ResourceBounds::default(), value, Vec::new(), element(0)).unwrap();
        assert_content_parity(&serde_json::to_vec(&content).unwrap());
    }
}

#[test]
fn every_data_type_property_matches_owned_content_normalization() {
    let template = serde_json::to_value(owned(Vec::new())).unwrap();
    let assertions = data_type_assertions::assertions().unwrap();
    assert_eq!(assertions.len(), 13);
    for assertion in assertions {
        let mut content = template.clone();
        content["value"] = serde_json::to_value(FactValue::DataType { assertion }).unwrap();
        assert_content_parity(&serde_json::to_vec(&content).unwrap());
    }
}

#[test]
fn defaulted_content_fields_preserve_named_and_positional_owned_forms() {
    let base = serde_json::to_value(owned(Vec::new())).unwrap();
    assert_content_parity(&serde_json::to_vec(&base).unwrap());
    let mut explicit = base.clone();
    let object = explicit.as_object_mut().unwrap();
    for field in ["anchor", "detail", "decision"] {
        object.insert(field.to_owned(), serde_json::Value::Null);
    }
    object.insert("dependencies".to_owned(), serde_json::json!([]));
    assert_content_parity(&serde_json::to_vec(&explicit).unwrap());
    let fields = content_fields::FIELDS;
    let values: Vec<_> = fields
        .iter()
        .map(|field| explicit[*field].clone())
        .collect();
    for length in 6..=fields.len() {
        assert_content_parity(&serde_json::to_vec(&values[..length]).unwrap());
    }
}

#[test]
fn matching_anchors_are_omitted_and_foreign_anchors_remain_in_both_codecs() {
    for input in [
        InputIdentity::of_content(b"image"),
        InputIdentity::of_content(b"foreign"),
    ] {
        for stage in [ImageStage::RuntimeImage, ImageStage::FileImage] {
            let anchor = ImageAnchor::builder().input(input).stage(stage).build();
            let mut value = serde_json::to_value(owned(Vec::new())).unwrap();
            value["anchor"] = serde_json::to_value(anchor).unwrap();
            let bytes = serde_json::to_vec(&value).unwrap();
            let original: ClaimContent = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(original.anchor(), Some(anchor));
            let stored = serde_json::to_value(&original).unwrap();
            assert_eq!(
                stored.get("anchor").is_none(),
                anchor.matches(original.element())
            );
            assert_content_parity(&bytes);
        }
    }
}

#[test]
fn every_address_only_value_preserves_its_original_subject_domain_cause() {
    let bounds = ResourceBounds::default();
    let type_id = precision_types::TypeId::from_digest([7; 32]);
    let subject = Element::Type { type_id };
    let mut refused = BTreeSet::new();
    for value in fact_fixtures::values().unwrap() {
        let kind = value.kind();
        let valid = owned_value_at(&bounds, value.clone(), Vec::new(), element(0)).unwrap();
        let mut fields = serde_json::to_value(valid).unwrap();
        fields["element"] = serde_json::to_value(subject).unwrap();
        let bytes = serde_json::to_vec(&fields).unwrap();
        if matches!(
            kind,
            FactKind::Name | FactKind::Comment | FactKind::DataType | FactKind::CallingConvention
        ) {
            assert_content_parity(&bytes);
        } else {
            let expected = ClaimError::AddressRequired { kind, type_id };
            assert_eq!(
                owned_value_at(&bounds, value, Vec::new(), subject).unwrap_err(),
                expected
            );
            assert!(
                serde_json::from_slice::<ClaimContent>(&bytes)
                    .unwrap_err()
                    .is_data()
            );
            assert_all_content_domain_causes(&bytes, expected);
            refused.insert(kind);
        }
    }
    assert_eq!(
        refused,
        BTreeSet::from([
            FactKind::Prototype,
            FactKind::NoReturn,
            FactKind::FunctionBoundaries,
            FactKind::CallTargets,
            FactKind::CrossReferences,
            FactKind::SwitchLayout,
            FactKind::SwitchTargets
        ])
    );
}

#[test]
fn decision_authority_and_nondecision_values_keep_the_owned_domain_cause() {
    let decision = ClaimDecision::builder()
        .conflict("11".repeat(32).parse().unwrap())
        .predecessors(vec![ClaimId::from_digest([1; 32])])
        .build()
        .unwrap();
    for value in [
        FactValue::Name {
            name: SymbolName::new("main").unwrap(),
            role: NameRole::Primary,
        },
        FactValue::Comment {
            text: CommentText::new("reason").unwrap(),
        },
    ] {
        for source in [SourceClass::DebugInformation, SourceClass::HumanDecision] {
            let mut fields = serde_json::to_value(
                owned_value(&ResourceBounds::default(), value.clone(), Vec::new()).unwrap(),
            )
            .unwrap();
            fields["source"] = serde_json::to_value(source).unwrap();
            fields["decision"] = serde_json::to_value(&decision).unwrap();
            let bytes = serde_json::to_vec(&fields).unwrap();
            let expected = match (source, value.kind()) {
                (SourceClass::DebugInformation, _) => {
                    Some(ClaimDecisionError::RequiresHuman { found: source })
                }
                (_, FactKind::Comment) => Some(ClaimDecisionError::NonDecisionValue {
                    kind: FactKind::Comment,
                }),
                _ => None,
            };
            assert_eq!(decision.validate_for(&value, source).err(), expected);
            if let Some(expected) = expected {
                assert!(
                    serde_json::from_slice::<ClaimContent>(&bytes)
                        .unwrap_err()
                        .is_data()
                );
                assert_all_content_domain_causes(&bytes, ClaimError::Decision(expected));
            } else {
                assert_content_parity(&bytes);
            }
        }
    }
}

fn assert_all_content_domain_causes(bytes: &[u8], expected: ClaimError) {
    assert_content_domain_cause::<ClaimContent>(bytes, expected);
    assert_content_domain_cause::<Buffered<ClaimContent>>(bytes, expected);
    assert_content_domain_cause::<source_reference::Reference<ClaimContent>>(bytes, expected);
}

#[test]
fn target_reference_dispatch_and_function_entry_failures_keep_their_exact_subjects() {
    use precision_binary_model::{ByteCount, FileOffset, StageRange};
    use precision_claims::{
        CrossReference, CrossReferenceKind, FunctionBody, FunctionBodyError, Membership,
        ReferenceAssertion, SetAssertion, SetExtent, SwitchEntryEncoding, SwitchLayout,
        SwitchLayoutError,
    };

    let address = StageAddress::RuntimeImage(VirtualAddress::new(0));
    let foreign = StageAddress::FileImage(FileOffset::new(16));
    let storage = StageRange::new(foreign, 16).unwrap();
    let targets = SetAssertion::builder()
        .members(BTreeSet::from([foreign]))
        .extent(SetExtent::Closed)
        .build();
    let cases = [
        (
            FactValue::CallTargets {
                targets: targets.clone(),
            },
            ClaimError::TargetStageMismatch {
                element: address,
                target: foreign,
            },
        ),
        (
            FactValue::SwitchTargets { targets },
            ClaimError::SwitchTargetStageMismatch {
                element: address,
                target: foreign,
            },
        ),
        (
            FactValue::CrossReferences {
                assertion: ReferenceAssertion::builder()
                    .reference(
                        CrossReference::builder()
                            .target(foreign)
                            .kind(CrossReferenceKind::Call)
                            .build(),
                    )
                    .membership(Membership::Included)
                    .build(),
            },
            ClaimError::ReferenceStageMismatch {
                element: address,
                target: foreign,
            },
        ),
        (
            FactValue::FunctionBoundaries {
                body: FunctionBody::new(vec![storage]).unwrap(),
            },
            ClaimError::FunctionBody(FunctionBodyError::EntryOutside { entry: address }),
        ),
        (
            FactValue::SwitchLayout {
                layout: SwitchLayout::builder()
                    .storage(storage)
                    .entry_size(ByteCount::new(4))
                    .encoding(SwitchEntryEncoding::Relative { base: foreign })
                    .build()
                    .unwrap(),
            },
            ClaimError::SwitchLayout(SwitchLayoutError::DispatchStageMismatch {
                dispatch: address,
                storage,
            }),
        ),
    ];
    for (value, expected) in cases {
        assert_eq!(
            owned_value_at(
                &ResourceBounds::default(),
                value.clone(),
                Vec::new(),
                element(0)
            )
            .unwrap_err(),
            expected
        );
        let mut fields = serde_json::to_value(owned(Vec::new())).unwrap();
        fields["element"] = serde_json::to_value(element(0)).unwrap();
        fields["value"] = serde_json::to_value(value).unwrap();
        let bytes = serde_json::to_vec(&fields).unwrap();
        assert!(
            serde_json::from_slice::<ClaimContent>(&bytes)
                .unwrap_err()
                .is_data()
        );
        assert_all_content_domain_causes(&bytes, expected);
    }
}

fn assert_content_domain_cause<T: SourceModel>(bytes: &[u8], expected: ClaimError) {
    source_domain::assert_domain_cause::<T, ClaimError>(bytes, &expected);
}

#[test]
fn content_delivery_preserves_single_stop_original_caller_cause_and_unwind() {
    let bytes = serde_json::to_vec(&owned(vec![key(1), key(2)])).unwrap();
    assert_content_delivery::<ClaimContent>(&bytes);
    assert_content_delivery::<Buffered<ClaimContent>>(&bytes);
    assert_content_delivery::<source_reference::Reference<ClaimContent>>(&bytes);
}

#[test]
fn original_content_workspace_peak_refuses_one_byte_below_and_releases_before_return() {
    let bytes = serde_json::to_vec(&owned(vec![key(1), key(2)])).unwrap();
    assert_content_workspace_boundary::<ClaimContent>(&bytes);
    assert_content_workspace_boundary::<Buffered<ClaimContent>>(&bytes);
    assert_content_workspace_boundary::<source_reference::Reference<ClaimContent>>(&bytes);
}

fn assert_content_workspace_boundary<T: SourceModel>(bytes: &[u8]) {
    let bounds = ResourceBounds::default();
    let admission = recording_admission::RecordingAdmission::new(&bounds);
    let memory = ScopedMemory::new(&admission);
    let sibling = memory.reserve(32).unwrap();
    let document = SourceDocument::parse(bytes, &memory).unwrap();
    assert_eq!(
        document
            .with_model::<T, Infallible>(&mut |_| { Ok(ControlFlow::Continue(())) })
            .unwrap(),
        Projection::Completed
    );
    let peak = admission.peak();
    assert!(peak > 32);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
    // A peak is the boundary of the admission it was measured under.
    // The default admission reuses admitted frames, so its boundary is measured on its own.
    let least = pass_memory::least_pass_memory(|bounds| {
        let memory = ScopedMemory::new(bounds);
        let Ok(_sibling) = memory.reserve(32) else {
            return false;
        };
        let Ok(document) = SourceDocument::parse(bytes, &memory) else {
            return false;
        };
        matches!(
            document.with_model::<T, Infallible>(&mut |_| Ok(ControlFlow::Continue(()))),
            Ok(Projection::Completed)
        )
    });
    assert!(least <= peak);
    for limit in [peak - 1, peak] {
        let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
        let admission = recording_admission::RecordingAdmission::new(&bounds);
        assert_content_at::<T, _>(bytes, &ScopedMemory::new(&admission), limit, peak);
    }
    for limit in [least - 1, least] {
        let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
        assert_content_at::<T, _>(bytes, &ScopedMemory::new(&bounds), limit, least);
    }
    eprintln!("content_original_workspace_peak_bytes={peak} default_admission_bytes={least}");
}

/// Projects under `limit`, whose admission completes the projection from `boundary` up and refuses it below.
fn assert_content_at<T, A>(bytes: &[u8], memory: &ScopedMemory<'_, A>, limit: u64, boundary: u64)
where
    T: SourceModel,
    A: ResourceAdmission<Error = ResourceBoundError>,
{
    let sibling = memory.reserve(32).unwrap();
    let document = SourceDocument::parse(bytes, memory).unwrap();
    let mut calls = 0;
    let outcome = document.with_model::<T, Infallible>(&mut |_| {
        calls += 1;
        Ok(ControlFlow::Continue(()))
    });
    if limit == boundary {
        assert_eq!(outcome.unwrap(), Projection::Completed);
        assert_eq!(calls, 1);
    } else {
        let error = outcome.unwrap_err();
        assert!(
            matches!(error, ModelSourceError::Source {
                source: SourceError::Admission {
                    source: ResourceBoundError::LimitReached {
                        bound: ResourceBound::PassMemory, limit: found, attempted,
                    }, ..
                },
            } if found == limit && attempted == boundary),
            "{error:?}"
        );
        assert_eq!(calls, 0);
    }
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

fn assert_content_delivery<T: SourceModel>(bytes: &[u8]) {
    source_delivery::assert_delivery::<T>(bytes, "content visitor unwind");
}

fn assert_content_parity(bytes: &[u8]) {
    let modes = [EmissionMode::Record, EmissionMode::Identity];
    source_parity::parity::<ClaimContent>(bytes, &modes);
    source_parity::parity_as::<Buffered<ClaimContent>, ClaimContent>(bytes, &modes);
    source_parity::parity_as::<source_reference::Reference<ClaimContent>, ClaimContent>(
        bytes, &modes,
    );
}

#[test]
fn complete_content_projects_large_metadata_without_retaining_owned_payloads() {
    let content = owned_value(
        &ResourceBounds::default(),
        FactValue::Comment {
            text: CommentText::new("c".repeat(CommentKind::MAX_BYTES)).unwrap(),
        },
        Vec::new(),
    )
    .unwrap();
    let bytes = encode_record(&content).unwrap();
    drop(content);
    assert_bounded_content::<ClaimContent>(&bytes);
    assert_bounded_content::<Buffered<ClaimContent>>(&bytes);
    assert_bounded_content::<source_reference::Reference<ClaimContent>>(&bytes);
}

fn assert_bounded_content<T: SourceModel>(bytes: &[u8]) {
    bounded_source::assert_bounded_source_with_workspace::<T>(
        bytes,
        bytes,
        16384,
        4096,
        32,
        "claim_content",
    );
}

/// The streamed claim under `bounds`: the same entry policy applied through the document's admission.
fn streamed_within(bounds: &ResourceBounds, text: &[u8]) -> Result<Vec<u8>, String> {
    let memory = ScopedMemory::new(bounds);
    let document = SourceDocument::parse(text, &memory).map_err(|error| format!("{error:?}"))?;
    let mut emitted = Vec::new();
    let outcome = document.with_model::<ClaimContent, Infallible>(&mut |value| {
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
fn an_entry_budget_refuses_the_same_dependencies_on_both_the_owned_and_the_streamed_path() {
    let (low, high) = (key(1), key(2));
    let tight = ResourceBounds::builder().entry_count(1).build();
    let owned_error = owned_within(&tight, vec![low, high]).unwrap_err();
    let mut cause: &(dyn Error + 'static) = &owned_error;
    while cause.downcast_ref::<ResourceBoundError>().is_none() {
        cause = cause
            .source()
            .expect("original entry refusal remains walkable");
    }
    assert_eq!(
        cause.downcast_ref::<ResourceBoundError>(),
        Some(&ResourceBoundError::LimitReached {
            bound: ResourceBound::EntryCount,
            limit: 1,
            attempted: 2,
        })
    );
    let bytes = text_with(&[low, high]);
    let memory = ScopedMemory::new(&tight);
    let document = SourceDocument::parse(&bytes, &memory).unwrap();
    let error = document
        .with_model::<ClaimContent, Infallible>(&mut |_| {
            panic!("over-budget dependencies reached the consumer")
        })
        .unwrap_err();
    assert!(
        matches!(
            error,
            ModelSourceError::Source {
                source: SourceError::Admission {
                    source: ResourceBoundError::LimitReached {
                        bound: ResourceBound::EntryCount,
                        limit: 1,
                        attempted: 2,
                    },
                    ..
                },
            }
        ),
        "{error:?}"
    );
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn an_entry_budget_admits_the_same_dependencies_on_both_paths_with_the_same_record() {
    let (low, high) = (key(1), key(2));
    let roomy = ResourceBounds::builder().entry_count(2).build();
    let owned_claim = owned_within(&roomy, vec![low, high]).unwrap();
    assert_eq!(
        streamed_within(&roomy, &text_with(&[low, high])),
        Ok(encode_record(&owned_claim).unwrap())
    );
}
