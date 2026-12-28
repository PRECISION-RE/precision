//! Declared child validation preserves provider-backed staged operations.
#![cfg(test)]
#![forbid(unsafe_code)]

use precision_project_format::EmissionMode;
use precision_wire_model::{
    BufferedSource, BufferedSourceModel, ModelProjectionError, ModelVisitor, Projection,
    ScalarSourceError, SourceContract, SourceModel, SourceNode, SourceShapeError, StagedSource,
};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

#[path = "support/source_parity.rs"]
mod source_parity;

#[derive(Debug, Serialize, Deserialize, WireModel)]
#[serde(transparent)]
#[wire(view = StagedTextView)]
struct StagedText(String);

impl SourceModel for StagedText {
    type Error = ScalarSourceError;
    const SOURCE_CONTRACT: SourceContract = SourceContract::Staged;
    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError>
    {
        <String as SourceModel>::visit_source_failure_diagnostics(source, visitor)
    }
    fn with_source(
        _operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        _: SourceNode<'_>,
        _: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        panic!("declared staged child must receive prepared input")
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
        precision_fixtures::model_projection::project_model_source::<String>(
            operation.context(),
            source.node(),
            visitor,
        )
    }
}
impl BufferedSourceModel for StagedText {
    type Error = ScalarSourceError;
    fn visit_buffered_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError>
    {
        <String as BufferedSourceModel>::visit_buffered_failure_diagnostics(source, visitor)
    }
    fn with_buffered_source(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: BufferedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        <String as BufferedSourceModel>::with_buffered_source(operation, source, visitor)
    }
}

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = NamedView)]
#[wire_source(error = NamedSourceError)]
struct Named {
    #[serde(rename(serialize = "emitted", deserialize = "input"))]
    value: StagedText,
}

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = OrdinaryView)]
#[wire_source(error = OrdinarySourceError)]
struct Ordinary(StagedText);

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[serde(transparent)]
#[wire(view = TransparentView)]
#[wire_source(error = TransparentSourceError)]
struct Transparent(StagedText);

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = ExternalView)]
#[wire_source(error = ExternalSourceError)]
enum External {
    Newtype(StagedText),
    Named { value: StagedText },
    Ordinary(Ordinary),
    Transparent(Transparent),
}

#[test]
fn named_and_positional_fields_validate_through_their_occurrence() {
    for input in [br#"{"input":"text"}"#.as_slice(), br#"["text"]"#] {
        source_parity::parity::<Named>(input, &[EmissionMode::Record, EmissionMode::Identity]);
    }
}

#[test]
fn external_payloads_preserve_the_provider_during_validation_and_replay() {
    for input in [
        br#"{"Newtype":"text"}"#.as_slice(),
        br#"{"Named":{"value":"text"}}"#,
        br#"{"Ordinary":"text"}"#,
        br#"{"Transparent":"text"}"#,
    ] {
        source_parity::parity::<External>(input, &[EmissionMode::Record, EmissionMode::Identity]);
    }
}

#[test]
fn ordinary_and_transparent_wrappers_forward_the_child_contract() {
    assert_eq!(Ordinary::SOURCE_CONTRACT, SourceContract::Staged);
    assert_eq!(Transparent::SOURCE_CONTRACT, SourceContract::Staged);
    source_parity::parity::<Ordinary>(
        br#""text""#,
        &[EmissionMode::Record, EmissionMode::Identity],
    );
    source_parity::parity::<Transparent>(
        br#""text""#,
        &[EmissionMode::Record, EmissionMode::Identity],
    );
}

type AliasedOption = Option<StagedText>;

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = OptionalView)]
#[wire_source(error = OptionalSourceError)]
struct Optional {
    #[serde(skip_serializing_if = "Option::is_none")]
    value: AliasedOption,
}

#[test]
fn optional_staged_children_preserve_presence_and_both_buffered_compositions() {
    assert_eq!(
        <Option<StagedText>>::SOURCE_CONTRACT,
        SourceContract::Staged
    );
    for input in [br#""text""#.as_slice(), br"null"] {
        source_parity::parity::<Option<StagedText>>(
            input,
            &[EmissionMode::Record, EmissionMode::Identity],
        );
        source_parity::parity_as::<
            precision_wire_model::Buffered<Option<StagedText>>,
            Option<StagedText>,
        >(input, &[EmissionMode::Record, EmissionMode::Identity]);
        source_parity::parity_as::<
            Option<precision_wire_model::Buffered<StagedText>>,
            Option<StagedText>,
        >(input, &[EmissionMode::Record, EmissionMode::Identity]);
    }
    for input in [
        br"{}".as_slice(),
        br#"{"value":null}"#,
        br#"{"value":"text"}"#,
        br"[null]",
        br#"["text"]"#,
    ] {
        source_parity::parity::<Optional>(input, &[EmissionMode::Record, EmissionMode::Identity]);
    }
}

#[derive(WireSource)]
#[wire_source(error = AcquiredSourceError)]
struct Acquired(precision_wire_model::Buffered<StagedText>);

#[derive(WireSource)]
#[serde(transparent)]
#[wire_source(error = TransparentAcquiredSourceError)]
struct TransparentAcquired(precision_wire_model::Buffered<StagedText>);

#[test]
fn ordinary_and_transparent_wrappers_forward_complete_acquisition_separately() {
    assert_eq!(Acquired::SOURCE_CONTRACT, SourceContract::Buffered);
    assert_eq!(
        TransparentAcquired::SOURCE_CONTRACT,
        SourceContract::Buffered
    );
    source_parity::parity_as::<Acquired, StagedText>(
        br#""text""#,
        &[EmissionMode::Record, EmissionMode::Identity],
    );
    source_parity::parity_as::<TransparentAcquired, StagedText>(
        br#""text""#,
        &[EmissionMode::Record, EmissionMode::Identity],
    );
}

struct MarkerOnly;
impl SourceModel for MarkerOnly {
    type Error = std::convert::Infallible;
    const SOURCE_CONTRACT: SourceContract = SourceContract::Staged;
    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        _visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError>
    {
        match *source {}
    }
    fn with_source(
        _operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        _: SourceNode<'_>,
        _: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        panic!("unsupported staged child must not fall back to direct conversion")
    }
}

#[derive(WireSource)]
#[wire_source(error = UnsupportedSourceError)]
struct Unsupported(MarkerOnly);

#[test]
fn wrapper_refusals_preserve_domain_and_capability_categories_before_effects() {
    use precision_project_format::{ModelSourceError, SourceDocument, SourceError};
    use precision_resource_bounds::ResourceBounds;
    use precision_resource_bounds::ScopedMemory;
    use precision_wire_model::{ProjectionError, SourceShape, SourceStagingError};
    use std::convert::Infallible;
    use std::ops::ControlFlow;
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(b"null", &memory).unwrap();
    assert!(serde_json::from_slice::<Ordinary>(b"null").is_err());
    assert!(serde_json::from_slice::<Transparent>(b"null").is_err());
    let mut effects = 0;
    let mut visit = |_: &dyn precision_wire_model::WireValue| {
        effects += 1;
        Ok::<_, Infallible>(ControlFlow::Continue(()))
    };
    assert!(matches!(
        document.with_model::<Ordinary, Infallible>(&mut visit),
        Err(ModelSourceError::Domain {
            source: OrdinarySourceError::Field(ScalarSourceError::Shape(
                SourceShapeError::Mismatch {
                    expected: SourceShape::Text,
                    found: SourceShape::Null
                }
            ))
        })
    ));
    assert!(matches!(
        document.with_model::<Transparent, Infallible>(&mut visit),
        Err(ModelSourceError::Domain {
            source: TransparentSourceError::Field(ScalarSourceError::Shape(
                SourceShapeError::Mismatch {
                    expected: SourceShape::Text,
                    found: SourceShape::Null
                }
            ))
        })
    ));
    assert!(
        matches!(document.with_model::<Unsupported, Infallible>(&mut visit), Err(ModelSourceError::Source { source: SourceError::Projection { source: ProjectionError::Staging(SourceStagingError::UnsupportedModel { target }) } }) if target == std::any::type_name::<MarkerOnly>())
    );
    assert_eq!(effects, 0);
    assert!(matches!(
        precision_fixtures::model_projection::project_model_source::<Ordinary>(
            &::precision_wire_model::SourceContext::refusing(),
            SourceNode::Null,
            &mut |_| {
                effects += 1;
                ControlFlow::Continue(())
            }
        ),
        Err(ModelProjectionError::Staging {
            source: SourceStagingError::UnpreparedNode
        })
    ));
    assert!(matches!(
        precision_fixtures::model_projection::project_model_source::<Option<StagedText>>(
            &::precision_wire_model::SourceContext::refusing(),
            SourceNode::Null,
            &mut |_| {
                effects += 1;
                ControlFlow::Continue(())
            }
        ),
        Err(ModelProjectionError::Staging {
            source: SourceStagingError::UnpreparedNode
        })
    ));
    assert_eq!(effects, 0);
    assert_eq!(memory.retained_bytes(), 0);
}
