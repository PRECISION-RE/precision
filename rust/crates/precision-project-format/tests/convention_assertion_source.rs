//! A streamed convention assertion constructs its owned value and its storage through the pass context.
#![cfg(test)]
#![forbid(unsafe_code)]

use std::convert::Infallible;
use std::ops::ControlFlow;

use precision_claims::ConventionAssertion;
use precision_project_format::{
    ByteSink, EmissionMode, SourceDocument, SourceError, emit_scoped, encode_record,
};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{
    Buffered, Projection, ProjectionError, SourceContext, SourceModel, SourceNode, SourceValue,
    SourceVisitor, with_constructed_model_value,
};

#[path = "support/owned_capacity.rs"]
mod owned_capacity;
use owned_capacity::{OneShotCapacity, check_owned_capacity};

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

const STACK_CLEANUP: &str = r#"{"component":"stack_cleanup","bytes":"8"}"#;

const PARAMETER_LOCATION: &str = r#"{"component":"parameter_location","index":0,"storage":{"size":"32","pieces":[{"value_offset":"0","location":{"kind":"register","slice":{"register":{"bank":"general","register":"Eax"},"offset":"0","size":"32"}}}]}}"#;

const UNSORTED_STORAGE: &str = r#"{"component":"parameter_location","index":0,"storage":{"size":"32","pieces":[{"value_offset":"16","location":{"kind":"register","slice":{"register":{"bank":"general","register":"Eax"},"offset":"16","size":"16"}}},{"value_offset":"0","location":{"kind":"register","slice":{"register":{"bank":"general","register":"Eax"},"offset":"0","size":"16"}}}]}}"#;

#[test]
fn nested_storage_validation_preserves_its_semantic_rejection() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(UNSORTED_STORAGE.as_bytes(), &memory).unwrap();
    let refusal = document.with_model::<ConventionAssertion, Infallible>(&mut |_| {
        panic!("noncanonical storage reached visitor")
    });
    let Err(precision_project_format::ModelSourceError::Domain { source }) = refusal else {
        panic!("noncanonical storage must return its model error: {refusal:?}");
    };
    assert_eq!(
        ConventionAssertion::classify_source_failure(&source),
        precision_wire_model::SourceFailureClass::SemanticRejection
    );
    let mut leaf: Option<&(dyn std::error::Error + 'static)> = Some(&source);
    while let Some(cause) = leaf {
        if matches!(
            cause.downcast_ref::<precision_wire_model::CanonicalSequenceError>(),
            Some(precision_wire_model::CanonicalSequenceError::NotCanonical { .. }),
        ) {
            return;
        }
        leaf = cause.source();
    }
    panic!("the original strict-order refusal must survive: {source:?}");
}

#[test]
fn claim_validation_preserves_nested_storage_rejection() {
    use precision_claims::Claim;

    let claim = parameter_location_claim();
    let mut wire = serde_json::to_value(claim).unwrap();
    let mut wrong_identity = wire.clone();
    let identity = wrong_identity
        .get("id")
        .and_then(serde_json::Value::as_str)
        .expect("claim identity")
        .to_owned();
    let mut changed_identity = identity;
    let last = changed_identity.pop().expect("nonempty claim identity");
    changed_identity.push(if last == '0' { '1' } else { '0' });
    wrong_identity["id"] = serde_json::Value::String(changed_identity);
    let size = wire
        .pointer_mut("/content/value/assertion/storage/size")
        .expect("parameter storage size");
    assert_eq!(size.as_str(), Some("32"));
    *size = serde_json::Value::String("0".to_owned());
    let bytes = serde_json::to_vec(&wire).unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(&bytes, &memory).unwrap();
    let refusal =
        document.with_model::<Claim, Infallible>(&mut |_| panic!("invalid claim reached visitor"));
    let Err(precision_project_format::ModelSourceError::Domain { source }) = refusal else {
        panic!("invalid storage must refuse the claim: {refusal:?}");
    };
    assert_eq!(
        Claim::classify_source_failure(&source),
        precision_wire_model::SourceFailureClass::SemanticRejection
    );
    let mut cause: Option<&(dyn std::error::Error + 'static)> = Some(&source);
    let mut storage_failure = false;
    let mut zero_size = false;
    while let Some(current) = cause {
        storage_failure |= current.is::<<precision_abi::ValueStorage as SourceModel>::Error>();
        zero_size |= matches!(
            current.downcast_ref::<precision_abi::StorageError>(),
            Some(precision_abi::StorageError::ZeroValueSize)
        );
        cause = current.source();
    }
    assert!(
        storage_failure,
        "the nested value storage failure must survive the claim error"
    );
    assert!(
        zero_size,
        "the original zero size refusal must survive the claim error"
    );
    let wrong_identity_bytes = serde_json::to_vec(&wrong_identity).unwrap();
    let wrong_identity_document = SourceDocument::parse(&wrong_identity_bytes, &memory).unwrap();
    let mismatch = wrong_identity_document
        .with_model::<Claim, Infallible>(&mut |_| panic!("mismatched claim reached visitor"));
    let Err(precision_project_format::ModelSourceError::Domain {
        source: identity_failure,
    }) = mismatch
    else {
        panic!("changed identity must refuse the claim: {mismatch:?}");
    };
    assert_ne!(
        std::mem::discriminant(&source),
        std::mem::discriminant(&identity_failure)
    );
}

fn parameter_location_claim() -> precision_claims::Claim {
    use precision_abi::ParameterIndex;
    use precision_attribution::{AttributionRecord, AuthorName, ClientName, TrackingLevel};
    use precision_binary_model::{InputIdentity, StageAddress, VirtualAddress};
    use precision_claims::{
        Claim, ClaimContent, Element, EvidenceClass, FactValue, Producer, ProducerName,
        ProducerVersion, SourceClass,
    };

    let assertion: ConventionAssertion = serde_json::from_str(PARAMETER_LOCATION).unwrap();
    let ConventionAssertion::ParameterLocation { storage, .. } = assertion else {
        panic!("expected parameter storage")
    };
    let record = AttributionRecord::builder()
        .client(ClientName::new("test").unwrap())
        .author(AuthorName::new("test").unwrap())
        .build();
    Claim::new(
        ClaimContent::builder()
            .bounds(&ResourceBounds::default())
            .element(Element::new(
                InputIdentity::of_content(b"image"),
                StageAddress::RuntimeImage(VirtualAddress::new(1)),
            ))
            .value(FactValue::CallingConvention {
                assertion: ConventionAssertion::ParameterLocation {
                    index: ParameterIndex::new(0),
                    storage,
                },
            })
            .source(SourceClass::HumanDecision)
            .producer(
                Producer::builder()
                    .name(ProducerName::new("test").unwrap())
                    .version(ProducerVersion::new("1.0.0").unwrap())
                    .build(),
            )
            .attribution(TrackingLevel::Complete.project(&record))
            .evidence(EvidenceClass::Exact)
            .build()
            .unwrap(),
    )
}

#[test]
fn a_stack_cleanup_streams_to_the_record_of_its_owned_value() {
    let owned: ConventionAssertion = serde_json::from_str(STACK_CLEANUP).unwrap();
    assert_eq!(
        projected_record::<ConventionAssertion>(STACK_CLEANUP.as_bytes()),
        Ok(encode_record(&owned).unwrap())
    );
}

#[test]
fn a_parameter_location_streams_to_the_record_of_its_owned_storage() {
    let owned: ConventionAssertion = serde_json::from_str(PARAMETER_LOCATION).unwrap();
    assert_eq!(
        projected_record::<ConventionAssertion>(PARAMETER_LOCATION.as_bytes()),
        Ok(encode_record(&owned).unwrap())
    );
}

#[test]
fn an_out_of_order_storage_inside_the_assertion_is_refused() {
    let error = projected_record::<ConventionAssertion>(UNSORTED_STORAGE.as_bytes()).unwrap_err();
    assert!(error.contains("Order"), "{error}");
}

#[test]
fn explicit_staged_and_buffered_assertions_keep_the_original_backing_until_delivery() {
    let label = r#"{"component":"label","name":"custom_é_𐀀"}"#;
    let output = PARAMETER_LOCATION.replace("parameter_location", "return_location");
    let storage_capacity = (4, size_of::<precision_abi::StoragePiece>() as u64);
    for (text, request) in [
        (label, (1, "custom_é_𐀀".len() as u64)),
        (PARAMETER_LOCATION, storage_capacity),
        (output.as_str(), storage_capacity),
    ] {
        check_owned_capacity::<ConventionAssertion>(text, request);
        check_owned_capacity::<Buffered<ConventionAssertion>>(text, request);
    }
}

#[test]
fn owned_sequence_keeps_child_backing_and_its_own_capacity() {
    let assertions =
        r#"[{"component":"label","name":"first"},{"component":"label","name":"second"}]"#;
    check_owned_capacity::<Vec<ConventionAssertion>>(assertions, (1, "second".len() as u64));
    check_owned_capacity::<Vec<ConventionAssertion>>(
        assertions,
        (4, size_of::<ConventionAssertion>() as u64),
    );
}

#[derive(Debug)]
struct RepeatedStagedSource<'a> {
    source: &'a dyn SourceValue,
    account: &'a OneShotCapacity,
}

impl SourceValue for RepeatedStagedSource<'_> {
    fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
        self.source.visit_source_root(visitor)
    }

    fn visit_staged_source_root(
        &self,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, ProjectionError> {
        let first = self.source.visit_staged_source_root(visitor)?;
        if first.is_break() {
            return Ok(first);
        }
        assert!(self.account.capacity_live.get());
        self.source.visit_staged_source_root(visitor)
    }
}

#[test]
fn a_repeated_staged_root_retires_the_original_backing_without_delivery() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let bytes = br#"{"assertion":{"component":"label","name":"cdecl"}}"#;
    let document = SourceDocument::parse(bytes, &memory).unwrap();
    let account = OneShotCapacity::new((1, 5), false);
    let context = SourceContext::charged(&account);
    let sibling = context.reserve(1, 31).unwrap();
    let projected = document.project(&mut |_, node| {
        let SourceNode::Object(object) = node else {
            panic!("expected assertion wrapper");
        };
        object.visit_member_occurrences(&mut |_, occurrence| {
            let source = RepeatedStagedSource {
                source: &occurrence,
                account: &account,
            };
            let failure = with_constructed_model_value::<ConventionAssertion, _, ()>(
                &context,
                &source,
                |_| panic!("a repeated staged root cannot deliver its value"),
            )
            .expect_err("the staged root repeated");
            let mut cause: Option<&(dyn std::error::Error + 'static)> = Some(&failure);
            let mut repeated = false;
            while let Some(error) = cause {
                repeated |=
                    error.downcast_ref::<ProjectionError>() == Some(&ProjectionError::RepeatedRoot);
                cause = error.source();
            }
            assert!(
                repeated,
                "the original protocol cause must survive: {failure:?}"
            );
            assert_eq!(account.attempts.get(), 1);
            assert!(!account.capacity_live.get());
            assert_eq!(account.total.get(), 31);
            ControlFlow::Break(())
        })
    });
    assert!(matches!(
        projected,
        Err(SourceError::Projection {
            source: ProjectionError::RepeatedRoot,
        })
    ));
    drop(sibling);
    assert_eq!(account.total.get(), 0);
    assert_eq!(memory.retained_bytes(), 0);
}
