//! Attribution sources preserve declared text without retaining owned field strings.

#![forbid(unsafe_code)]
#![cfg(test)]

use std::convert::Infallible;
use std::error::Error;
use std::ops::ControlFlow;

use precision_attribution::{
    AttributionRecord, AuthorKind, AuthorName, ClientKind, ClientName, DecisionOrigin,
    LlmParticipation, MinimalAttribution, ModelKind, ModelName, ReducedAttribution,
    TrackedAttribution, TrackingLevel,
};
use precision_bounded_text::{TextKind, TextValueError};
use precision_project_format::{
    CountSink, EmissionMode, ModelSourceError, SourceDocument, emit_scoped, encode_record,
};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{
    Buffered, ModelProjectionError, ModelVisitor, Projection, SourceConstruction, SourceContract,
    SourceModel, SourceNode, StagedSource,
};

#[path = "support/recording_admission.rs"]
mod recording_admission;
#[path = "support/source_parity.rs"]
mod source_parity;
#[path = "support/source_reference.rs"]
mod source_reference;

struct ConstructedAttribution;

impl SourceModel for ConstructedAttribution {
    type Error = <TrackedAttribution as SourceModel>::Error;
    const SOURCE_CONTRACT: SourceContract = SourceContract::Staged;

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        TrackedAttribution::visit_source_failure_diagnostics(source, visitor)
    }

    fn with_source(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        let ControlFlow::Continue(owned) = TrackedAttribution::construct_direct(operation, source)?
        else {
            return Ok(Projection::Stopped);
        };
        Ok(visitor(&owned).into())
    }

    fn with_staged_source(
        operation: &::precision_wire_model::ModelOperation<
            '_,
            '_,
            '_,
            ::precision_wire_model::ModelProjectionError<Self::Error>,
        >,
        source: StagedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, ModelProjectionError<Self::Error>> {
        let ControlFlow::Continue(owned) = TrackedAttribution::construct_staged(operation, source)?
        else {
            return Ok(Projection::Stopped);
        };
        Ok(visitor(&owned).into())
    }
}

fn complete_record() -> AttributionRecord {
    AttributionRecord::builder()
        .client(ClientName::new("c".repeat(ClientKind::MAX_BYTES)).unwrap())
        .author(AuthorName::new("a".repeat(AuthorKind::MAX_BYTES)).unwrap())
        .llm(LlmParticipation::new(
            Some(ModelName::new("m".repeat(ModelKind::MAX_BYTES)).unwrap()),
            DecisionOrigin::Llm,
        ))
        .build()
}

fn count_attribution<A: precision_resource_bounds::ResourceAdmission + ?Sized>(
    memory: &ScopedMemory<'_, A>,
    bytes: &[u8],
    expected: u64,
    calls: &mut usize,
) -> Result<
    Projection,
    ModelSourceError<
        A::Error,
        <TrackedAttribution as SourceModel>::Error,
        precision_project_format::EmissionError,
    >,
> {
    SourceDocument::parse(bytes, memory)
        .unwrap()
        .with_model::<TrackedAttribution, precision_project_format::EmissionError>(&mut |value| {
            *calls += 1;
            let mut output = CountSink::default();
            emit_scoped(value, EmissionMode::Record, &mut output)?;
            assert_eq!(output.count(), expected);
            Ok(ControlFlow::Continue(()))
        })
}

#[test]
fn complete_attribution_projects_without_retaining_its_field_strings() {
    let original = TrackingLevel::Complete.project(&complete_record());
    let canonical = encode_record(&original).unwrap();
    let refused_bounds = ResourceBounds::builder().pass_memory_bytes(256).build();
    assert_original_workspace_refusal(&canonical, 256);
    let bytes = String::from_utf8(canonical.clone())
        .unwrap()
        .replace('c', r"\u0063")
        .replace('a', r"\u0061")
        .replace('m', r"\u006d")
        .into_bytes();
    assert_eq!(
        serde_json::from_slice::<TrackedAttribution>(&bytes).unwrap(),
        original
    );
    drop(original);
    assert_original_workspace_refusal(&bytes, 512);
    assert_original_workspace_refusal(&bytes, 1024);
    assert_eq!(
        precision_wire_model::projection_checkpoint().unwrap(),
        ControlFlow::Continue(())
    );
    let calibration_bounds = ResourceBounds::default();
    let admission = recording_admission::RecordingAdmission::new(&calibration_bounds);
    let calibration_memory = ScopedMemory::new(&admission);
    let calibration_sibling = calibration_memory.reserve(32).unwrap();
    assert_eq!(
        count_attribution(&calibration_memory, &bytes, canonical.len() as u64, &mut 0).unwrap(),
        Projection::Completed
    );
    assert_eq!(calibration_memory.retained_bytes(), 32);
    drop(calibration_sibling);
    assert_eq!(calibration_memory.retained_bytes(), 0);
    let workspace = admission.peak();
    let short_bounds = ResourceBounds::builder()
        .pass_memory_bytes(workspace - 1)
        .build();
    let short_memory = ScopedMemory::new(&short_bounds);
    let short_sibling = short_memory.reserve(32).unwrap();
    let short =
        count_attribution(&short_memory, &bytes, canonical.len() as u64, &mut 0).unwrap_err();
    assert!(matches!(short, ModelSourceError::Source {
        source: precision_project_format::SourceError::Admission {
            source: precision_resource_bounds::ResourceBoundError::LimitReached {
                bound: precision_resource_bounds::ResourceBound::PassMemory, limit, attempted,
            }, ..
        }
    } if limit == workspace - 1 && attempted == workspace));
    assert_eq!(short_memory.retained_bytes(), 32);
    drop(short_sibling);
    assert_eq!(short_memory.retained_bytes(), 0);
    let bounds = ResourceBounds::builder()
        .pass_memory_bytes(workspace)
        .build();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let mut calls = 0;
    let allocations = allocation_counter::measure(|| {
        assert_eq!(
            count_attribution(&memory, &bytes, canonical.len() as u64, &mut calls).unwrap(),
            Projection::Completed
        );
    });
    assert_eq!(calls, 1);
    assert!(
        allocations.bytes_max
            <= refused_bounds.limit(precision_resource_bounds::ResourceBound::PassMemory) - 32,
        "{allocations:?}"
    );
    eprintln!(
        "attribution_source_bytes={} heap_peak_bytes={}",
        bytes.len(),
        allocations.bytes_max
    );
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

fn assert_original_workspace_refusal(bytes: &[u8], limit: u64) {
    let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let document = SourceDocument::parse(bytes, &memory).unwrap();
    let failure = document
        .with_model::<TrackedAttribution, Infallible>(&mut |_| {
            panic!("unadmitted attribution cannot reach its consumer")
        })
        .unwrap_err();
    assert!(matches!(
        failure,
        ModelSourceError::Source {
            source: precision_project_format::SourceError::Admission {
                offset: 0,
                source: precision_resource_bounds::ResourceBoundError::LimitReached {
                    bound: precision_resource_bounds::ResourceBound::PassMemory,
                    limit: actual_limit,
                    attempted,
                }
            }
        } if actual_limit == limit && attempted > limit
    ));
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn every_attribution_level_and_llm_form_matches_both_owned_codecs() {
    for llm in [
        None,
        Some(LlmParticipation::new(None, DecisionOrigin::Human)),
        Some(LlmParticipation::new(None, DecisionOrigin::Llm)),
        Some(LlmParticipation::new(
            Some(ModelName::new("modèle-𐐀-\"\\").unwrap()),
            DecisionOrigin::Human,
        )),
        Some(LlmParticipation::new(
            Some(ModelName::new("modèle-𐐀-\"\\").unwrap()),
            DecisionOrigin::Llm,
        )),
    ] {
        let mut record = AttributionRecord::builder()
            .client(ClientName::new("cli-é-𐐀").unwrap())
            .author(AuthorName::new("author-\"\\-𐐀").unwrap())
            .build();
        if let Some(llm) = llm {
            record = AttributionRecord::builder()
                .client(record.client().clone())
                .author(record.author().clone())
                .llm(llm)
                .build();
        }
        for level in TrackingLevel::ALL {
            let bytes = serde_json::to_vec(&level.project(&record)).unwrap();
            let modes = [EmissionMode::Record, EmissionMode::Identity];
            source_parity::parity::<TrackedAttribution>(&bytes, &modes);
            source_parity::parity_as::<Buffered<TrackedAttribution>, TrackedAttribution>(
                &bytes, &modes,
            );
            source_parity::parity_as::<
                source_reference::Reference<TrackedAttribution>,
                TrackedAttribution,
            >(&bytes, &modes);
        }
    }
}

#[test]
fn positional_fields_and_default_tails_keep_the_owned_accepted_forms() {
    let modes = [EmissionMode::Record, EmissionMode::Identity];
    source_parity::parity::<MinimalAttribution>(br#"["cli"]"#, &modes);
    source_parity::parity::<ReducedAttribution>(br#"["cli","human"]"#, &modes);
    for bytes in [
        br#"["cli","author"]"#.as_slice(),
        br#"["cli","author",null]"#,
        br#"["cli","author",[null,"human"]]"#,
        br#"["cli","author",["model","llm"]]"#,
    ] {
        source_parity::parity::<AttributionRecord>(bytes, &modes);
    }
    for bytes in [br#"[null,"human"]"#.as_slice(), br#"["model","llm"]"#] {
        source_parity::parity::<LlmParticipation>(bytes, &modes);
    }
    for bytes in [
        br#"{"level":"complete","client":"cli","author":"author"}"#.as_slice(),
        br#"{"level":"complete","client":"cli","author":"author","llm":null}"#,
        br#"{"level":"complete","client":"cli","author":"author","llm":{"decision_origin":"human"}}"#,
        br#"{"level":"minimal","client":"c\u006ci"}"#,
    ] {
        source_parity::parity::<TrackedAttribution>(bytes, &modes);
    }
}

#[test]
fn late_text_failures_preserve_the_original_typed_kind_and_decoded_length() {
    let oversized = format!("{}𐐀", "m".repeat(ModelKind::MAX_BYTES));
    for (model, expected) in [
        (
            "bad\nmodel".to_owned(),
            TextValueError::ControlCharacter {
                label: "model".into(),
            },
        ),
        (
            oversized,
            TextValueError::TooLong {
                label: "model".into(),
                max_bytes: ModelKind::MAX_BYTES,
                actual_bytes: ModelKind::MAX_BYTES + "𐐀".len(),
            },
        ),
    ] {
        let bytes = serde_json::to_vec(&serde_json::json!({
            "level": "complete", "client": "cli", "author": "author",
            "llm": {"model": model, "decision_origin": "human"}
        }))
        .unwrap();
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let document = SourceDocument::parse(&bytes, &memory).unwrap();
        let failure = document
            .with_model::<TrackedAttribution, Infallible>(&mut |_| {
                panic!("invalid attribution reached the visitor")
            })
            .unwrap_err();
        assert!(matches!(&failure, ModelSourceError::Domain { .. }));
        let mut cause: &(dyn Error + 'static) = &failure;
        loop {
            if let Some(actual) = cause.downcast_ref::<TextValueError>() {
                assert_eq!(actual, &expected);
                break;
            }
            cause = cause
                .source()
                .expect("walkable original text validation cause");
        }
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}

#[test]
fn borrowed_attribution_keeps_duplicate_unknown_and_required_field_guards() {
    trait DeclarationError {
        type Cause;
    }
    impl<T: Error + 'static> DeclarationError for precision_wire_model::ObjectModelError<T> {
        type Cause = T;
    }
    type MinimalSourceError = <MinimalAttribution as SourceModel>::Error;
    type MinimalFieldsError = <MinimalSourceError as DeclarationError>::Cause;
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let refuse = |bytes: &[u8]| {
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        let failure = document
            .with_model::<MinimalAttribution, Infallible>(&mut |_| {
                panic!("invalid declared fields reached the visitor")
            })
            .unwrap_err();
        eprintln!("attribution_declared_field_failure={failure:?}");
        failure
    };
    assert!(matches!(
        refuse(br#"{"client":"cli","client":"other"}"#),
        ModelSourceError::Domain {
            source: MinimalSourceError::Members(
                precision_wire_model::CollectionSourceError::Element {
                    index: 1,
                    source: MinimalFieldsError::Duplicate { field: "client" }
                }
            )
        }
    ));
    assert!(matches!(
        refuse(br#"{"client":"cli","author":"author"}"#),
        ModelSourceError::Domain {
            source: MinimalSourceError::Members(
                precision_wire_model::CollectionSourceError::Element {
                    index: 1,
                    source: MinimalFieldsError::Unknown { decoded_bytes: 6 }
                }
            )
        }
    ));
    assert!(matches!(
        refuse(br"{}"),
        ModelSourceError::Domain {
            source: MinimalSourceError::Declaration {
                source: MinimalFieldsError::Missing { field: "client" }
            }
        }
    ));
    assert!(matches!(
        refuse(br#"["cli","other"]"#),
        ModelSourceError::Domain {
            source: MinimalSourceError::Members(
                precision_wire_model::CollectionSourceError::Element {
                    index: 1,
                    source: MinimalFieldsError::UnexpectedElement {
                        expected_fields: 1,
                        index: 1
                    }
                }
            )
        }
    ));
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn stopped_and_unwound_attribution_visitors_release_only_their_own_grants() {
    for level in TrackingLevel::ALL {
        let bytes = encode_record(&level.project(&complete_record())).unwrap();
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let document = SourceDocument::parse(&bytes, &memory).unwrap();
        let mut calls = 0;
        assert_eq!(
            document
                .with_model::<TrackedAttribution, Infallible>(&mut |_| {
                    calls += 1;
                    Ok(ControlFlow::Break(()))
                })
                .unwrap(),
            Projection::Stopped
        );
        assert_eq!(calls, 1);
        assert_eq!(memory.retained_bytes(), 32);
        let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = document.with_model::<TrackedAttribution, Infallible>(&mut |_| {
                panic!("attribution visitor unwind")
            });
        }));
        assert!(panic.is_err());
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}

#[test]
fn explicit_owned_attribution_construction_remains_available() {
    for level in TrackingLevel::ALL {
        let expected = level.project(&complete_record());
        let bytes = encode_record(&expected).unwrap();
        source_parity::parity_as::<ConstructedAttribution, TrackedAttribution>(
            &bytes,
            &[EmissionMode::Record, EmissionMode::Identity],
        );
    }
}
