//! Constructed adjacently tagged enums: the tag and the content select the variant, which is constructed once.

#![forbid(unsafe_code)]
#![expect(
    clippy::unwrap_used,
    reason = "the fixture values are valid by construction"
)]

use std::cell::Cell;
use std::convert::Infallible;
use std::ops::ControlFlow;

use precision_binary_model::{FileOffset, StageAddress, VirtualAddress};
use precision_project_format::{
    ByteSink, EmissionMode, SourceDocument, emit_scoped, encode_record,
};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{
    BufferedSource, BufferedSourceConstruction, BufferedSourceModel, ModelVisitor, Projection,
    SourceConstruction, SourceModel, SourceNode,
};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[serde(tag = "stage", content = "address", rename_all = "snake_case")]
#[wire(view = StageView)]
#[wire_source(error = StageError, constructed, buffered_error = StageBufferedError)]
enum Stage {
    FileImage(FileOffset),
    RuntimeImage(VirtualAddress),
}

#[test]
fn constructed_adjacent_inspection_classifies_unknown_tag() {
    use precision_project_format::ModelSourceError;
    use precision_wire_model::SourceFailureClass;

    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(br#"{"stage":"unknown","address":0}"#, &memory).unwrap();
    let error = document
        .with_model::<Stage, Infallible>(&mut |_| Ok(ControlFlow::Continue(())))
        .unwrap_err();
    match error {
        ModelSourceError::Domain { source } => assert_eq!(
            Stage::classify_source_failure(&source),
            SourceFailureClass::SemanticRejection
        ),
        other => panic!("expected tag rejection, got {other:?}"),
    }
}

/// The same declaration without the constructed option: the projection the construction must agree with.
#[derive(WireSource)]
#[expect(
    dead_code,
    reason = "the twin is only projected, its variants are never constructed"
)]
#[serde(tag = "stage", content = "address", rename_all = "snake_case")]
#[wire_source(error = StageTwinError, buffered_error = StageTwinBufferedError)]
enum StageTwin {
    FileImage(FileOffset),
    RuntimeImage(VirtualAddress),
}

#[test]
fn prior_typed_stop_precedes_adjacent_envelope_shape_validation() {
    let context = precision_wire_model::SourceContext::refusing();
    let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
        assert_eq!(capture.capture(), Ok(true));
        assert!(matches!(
            Stage::construct_direct(
                &precision_wire_model::ModelOperation::raw(&context),
                SourceNode::Null
            ),
            Ok(ControlFlow::Break(()))
        ));
        assert!(matches!(
            StageTwin::with_source(
                &precision_wire_model::ModelOperation::raw(&context),
                SourceNode::Null,
                &mut |_| panic!("stopped visitor")
            ),
            Ok(Projection::Stopped)
        ));
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(
        matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
    );
}

thread_local! {
    static COUNTED_DIRECT: Cell<usize> = const { Cell::new(0) };
    static COUNTED_ACQUIRED: Cell<usize> = const { Cell::new(0) };
}

/// A bounded leaf that counts the constructions of its own occurrences under both entrances.
#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel)]
#[serde(transparent)]
#[wire(view = CountedView)]
struct Counted(u32);

impl SourceModel for Counted {
    type Error = <u32 as SourceModel>::Error;

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        <u32 as SourceModel>::visit_source_failure_diagnostics(source, visitor)
    }

    fn with_source(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        let ControlFlow::Continue(value) =
            <Self as SourceConstruction>::construct_direct(operation, source)?
        else {
            return Ok(Projection::Stopped);
        };
        Ok(visitor(&value).into())
    }
}

impl SourceConstruction for Counted {
    type Value = Self;

    fn construct_direct(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
    ) -> Result<ControlFlow<(), Self>, Self::Error> {
        COUNTED_DIRECT.set(COUNTED_DIRECT.get() + 1);
        Ok(<u32 as SourceConstruction>::construct_direct(operation, source)?.map_continue(Counted))
    }
}

impl BufferedSourceModel for Counted {
    type Error = <u32 as BufferedSourceModel>::Error;

    fn visit_buffered_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        <u32 as BufferedSourceModel>::visit_buffered_failure_diagnostics(source, visitor)
    }

    fn with_buffered_source(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: BufferedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        let ControlFlow::Continue(value) =
            <Self as BufferedSourceConstruction>::construct_buffered(operation, source)?
        else {
            return Ok(Projection::Stopped);
        };
        Ok(visitor(&value).into())
    }
}

impl BufferedSourceConstruction for Counted {
    type Value = Self;

    fn construct_buffered(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: BufferedSource<'_>,
    ) -> Result<ControlFlow<(), Self>, Self::Error> {
        COUNTED_ACQUIRED.set(COUNTED_ACQUIRED.get() + 1);
        Ok(
            <u32 as BufferedSourceConstruction>::construct_buffered(operation, source)?
                .map_continue(Counted),
        )
    }
}

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[serde(tag = "kind", content = "value")]
#[wire(view = CountingView)]
#[wire_source(error = CountingError, constructed, buffered_error = CountingBufferedError)]
enum Counting {
    Leaf(Counted),
}

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[serde(tag = "outer")]
#[wire(view = CountingParentView)]
#[wire_source(error = CountingParentError)]
enum CountingParent {
    Payload { nested: Counting },
}

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = LocatedView)]
#[wire_source(error = LocatedError, constructed, buffered_error = LocatedBufferedError)]
struct Located {
    stage: Stage,
}

#[test]
fn prior_typed_stop_precedes_constructed_named_shape_and_admission() {
    let context = precision_wire_model::SourceContext::refusing();
    let boundary = precision_wire_model::with_typed_failure_scope(|capture| {
        assert_eq!(capture.capture(), Ok(true));
        assert!(matches!(
            Located::construct_direct(
                &precision_wire_model::ModelOperation::raw(&context),
                SourceNode::Null
            ),
            Ok(ControlFlow::Break(()))
        ));
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(
        matches!(boundary, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
    );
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

/// The refusal of `text` under the declaration, as its complete debug form.
fn refusal<Declared: SourceModel>(text: &[u8]) -> String {
    projected_record::<Declared>(text).unwrap_err()
}

#[test]
fn the_constructed_stage_address_projects_the_record_of_the_address_it_names() {
    let expected = encode_record(&StageAddress::RuntimeImage(VirtualAddress::new(4096))).unwrap();
    assert_eq!(
        projected_record::<StageAddress>(br#"{"stage":"runtime_image","address":"4096"}"#),
        Ok(expected.clone())
    );
    assert_eq!(
        projected_record::<StageAddress>(br#"{"address":"4096","stage":"runtime_image"}"#),
        Ok(expected)
    );
}

#[test]
fn a_tag_first_object_projects_the_record_of_the_value_it_built() {
    let expected = encode_record(&Stage::FileImage(FileOffset::new(4096))).unwrap();
    assert_eq!(
        projected_record::<Stage>(br#"{"stage":"file_image","address":"4096"}"#),
        Ok(expected)
    );
}

#[test]
fn a_content_first_object_projects_the_record_of_the_value_it_built() {
    let expected = encode_record(&Stage::RuntimeImage(VirtualAddress::new(4096))).unwrap();
    assert_eq!(
        projected_record::<Stage>(br#"{"address":"4096","stage":"runtime_image"}"#),
        Ok(expected)
    );
}

#[test]
fn a_positional_envelope_projects_the_record_of_the_value_it_built() {
    let expected = encode_record(&Stage::RuntimeImage(VirtualAddress::new(4096))).unwrap();
    assert_eq!(
        projected_record::<Stage>(br#"["runtime_image","4096"]"#),
        Ok(expected)
    );
}

#[test]
fn the_constructed_refusals_agree_with_the_projection_of_the_declaration() {
    let refused: [&[u8]; 9] = [
        br#"{"stage":"other","address":"4096"}"#,
        br#"{"address":"4096"}"#,
        br#"{"stage":"file_image"}"#,
        br#"{"stage":"file_image","stage":"file_image","address":"4096"}"#,
        br#"{"stage":"file_image","address":"4096","address":"4096"}"#,
        br#"{"address":"4096","address":"4096","stage":"file_image"}"#,
        br#"["file_image"]"#,
        br#"["file_image","4096","4096"]"#,
        br#""file_image""#,
    ];
    for text in refused {
        let constructed = refusal::<Stage>(text);
        assert_eq!(
            constructed,
            refusal::<StageTwin>(text),
            "{}",
            String::from_utf8_lossy(text)
        );
    }
    for text in [
        br#"{"address":"01","stage":"runtime_image"}"#.as_slice(),
        br#"{"address":"18446744073709551616","stage":"runtime_image"}"#,
    ] {
        let constructed = refusal::<Stage>(text);
        assert!(constructed.contains("PayloadBuffered1"), "{constructed}");
        assert_eq!(constructed, refusal::<StageTwin>(text));
    }
}

#[test]
fn a_duplicate_content_is_refused_in_either_order_before_a_second_construction() {
    assert!(
        refusal::<Stage>(br#"{"stage":"file_image","address":"4096","address":"4096"}"#)
            .contains("DuplicateContent")
    );
    assert!(
        refusal::<Stage>(br#"{"address":"4096","address":"4096","stage":"file_image"}"#)
            .contains("DuplicateContent")
    );
}

/// The constructions of the payload by entrance, after one projection of `text`.
fn constructions_of<Declared: SourceModel>(text: &[u8]) -> (Vec<u8>, (usize, usize)) {
    COUNTED_DIRECT.set(0);
    COUNTED_ACQUIRED.set(0);
    let record = projected_record::<Declared>(text).unwrap();
    (record, (COUNTED_DIRECT.get(), COUNTED_ACQUIRED.get()))
}

#[test]
fn each_content_order_constructs_the_payload_once() {
    assert_eq!(
        constructions_of::<Counting>(br#"{"kind":"Leaf","value":7}"#).1,
        (1, 0),
        "tag first is constructed directly, once"
    );
    assert_eq!(
        constructions_of::<Counting>(br#"{"value":7,"kind":"Leaf"}"#).1,
        (0, 1),
        "content first is constructed from its acquisition, once"
    );
}

#[test]
fn an_acquired_parent_preserves_the_childs_construction_route() {
    let text = br#"{"outer":"Payload","nested":{"kind":"Leaf","value":7}}"#;
    let (record, (direct, acquired)) = constructions_of::<CountingParent>(text);
    let owned: CountingParent = serde_json::from_slice(text).unwrap();
    assert_eq!(record, encode_record(&owned).unwrap());
    assert_eq!(direct, 0);
    assert!(acquired > 0);
}

#[test]
fn a_constructed_adjacent_field_projects_through_its_buffered_construction_in_either_order() {
    let owned = Located {
        stage: Stage::RuntimeImage(VirtualAddress::new(4096)),
    };
    let expected = encode_record(&owned).unwrap();
    assert_eq!(
        projected_record::<Located>(br#"{"stage":{"stage":"runtime_image","address":"4096"}}"#),
        Ok(expected.clone())
    );
    assert_eq!(
        projected_record::<Located>(br#"{"stage":{"address":"4096","stage":"runtime_image"}}"#),
        Ok(expected)
    );
}
