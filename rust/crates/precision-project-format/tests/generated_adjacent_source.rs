//! Adjacent declarations retain tag order and actual acquired payload operations.
#![cfg(test)]
#![forbid(unsafe_code)]
use precision_project_format::{EmissionMode, SourceDocument};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{Buffered, Projection};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};
use std::{convert::Infallible, ops::ControlFlow};
#[path = "support/source_parity.rs"]
mod source_parity;

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
#[wire(view = AdjacentView)]
#[wire_source(error = AdjacentError, buffered_error = BufferedAdjacentError)]
enum Adjacent {
    Unit,
    Optional(Option<u16>),
    UnitNewtype(()),
    Wide(i128),
    Small(u16),
    Named {
        value: u16,
        #[serde(default)]
        optional: Option<u16>,
    },
}

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[serde(tag = "kind", content = "value")]
#[wire(view = GenericAdjacentView)]
#[wire_source(error = GenericAdjacentError, buffered_error = BufferedGenericAdjacentError)]
enum GenericAdjacent<T> {
    Number(T),
}

#[test]
fn generic_adjacent_projects_tag_first_and_content_first() {
    for bytes in [
        br#"{"kind":"Number","value":7}"#.as_slice(),
        br#"{"value":7,"kind":"Number"}"#,
    ] {
        let modes = &[EmissionMode::Record, EmissionMode::Identity];
        source_parity::parity::<GenericAdjacent<u16>>(bytes, modes);
        source_parity::parity_as::<Buffered<GenericAdjacent<u16>>, GenericAdjacent<u16>>(
            bytes, modes,
        );
    }
}

#[derive(Debug, Deserialize, WireSource)]
#[serde(tag = "kind", content = "value")]
#[wire_source(error = TupleInspectionError, buffered_error = BufferedTupleInspectionError)]
enum TupleInspection {
    Pair(u16, bool),
}

#[test]
fn adjacent_tuple_inspection_retains_nested_semantic_rejection() {
    use precision_project_format::ModelSourceError;
    use precision_wire_model::{SourceFailureClass, SourceModel};

    let TupleInspection::Pair(number, flag) = TupleInspection::Pair(7, true);
    assert_eq!((number, flag), (7, true));

    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document =
        SourceDocument::parse(br#"{"kind":"Pair","value":[7,"wrong"]}"#, &memory).unwrap();
    let error = document
        .with_model::<TupleInspection, Infallible>(&mut |_| Ok(ControlFlow::Continue(())))
        .unwrap_err();
    match error {
        ModelSourceError::Domain { source } => {
            assert_eq!(
                TupleInspection::classify_source_failure(&source),
                SourceFailureClass::SemanticRejection
            );
        }
        other => panic!("expected nested model rejection, got {other:?}"),
    }
}
#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[serde(tag = "outer")]
#[wire(view = ParentView)]
#[wire_source(error = ParentError, buffered_error = BufferedParentError)]
enum Parent {
    Payload { nested: Adjacent },
}

#[test]
fn finite_direct_payloads_and_named_object_forms_match_owned_normalization() {
    for bytes in [
        br#"{"kind":"unit"}"#.as_slice(),
        br#"{"kind":"unit","value":null}"#,
        br#"{"kind":"optional"}"#,
        br#"{"value":7,"kind":"small"}"#,
        br#"{"kind":{"small":null},"value":7}"#,
        br#"{"kind":"wide","value":170141183460469231731687303715884105727}"#,
        br#"{"kind":"named","value":{"value":7}}"#,
        br#"{"value":{"value":7,"optional":9},"kind":"named"}"#,
        br#"["unit",null]"#,
        br#"["named",{"value":7}]"#,
    ] {
        source_parity::parity::<Adjacent>(bytes, &[EmissionMode::Record, EmissionMode::Identity]);
    }
}
#[test]
fn inherited_owned_reacquisition_retains_unit_distinctions() {
    for bytes in [
        br#"{"outer":"Payload","nested":{"kind":"unit_newtype","value":{}}}"#.as_slice(),
        br#"{"outer":"Payload","nested":{"kind":{"unit_newtype":{}},"value":null}}"#,
        br#"{"outer":"Payload","nested":{"value":{},"kind":"unit_newtype"}}"#,
    ] {
        source_parity::parity::<Parent>(bytes, &[EmissionMode::Record, EmissionMode::Identity]);
    }
}
#[test]
fn payload_refusals_do_not_deliver_a_normalized_value() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for bytes in [
        br#"{"kind":"wide","value":1,"kind":"small"}"#.as_slice(),
        br#"{"value":1,"kind":"wide"}"#,
        br#"{"kind":"named","value":[1]}"#,
        br#"{"kind":"unit","value":{}}"#,
        br#"{"kind":"small","value":"x","kind":"unit"}"#,
        br#"["unit"]"#,
        br#"["small",7,0]"#,
    ] {
        assert!(serde_json::from_slice::<Adjacent>(bytes).is_err());
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        let mut effects = 0;
        assert!(
            document
                .with_model::<Adjacent, Infallible>(&mut |_| {
                    effects += 1;
                    Ok(ControlFlow::Continue(()))
                })
                .is_err()
        );
        assert_eq!(effects, 0);
    }
    let document = SourceDocument::parse(br#"{"kind":"small","value":7}"#, &memory).unwrap();
    assert_eq!(
        document
            .with_model::<Buffered<Adjacent>, Infallible>(&mut |_| Ok(ControlFlow::Continue(())))
            .unwrap(),
        Projection::Completed
    );
}

#[path = "support/source_reference.rs"]
mod source_reference;
use source_reference::Reference;
#[derive(Debug, Serialize, Deserialize, WireModel)]
#[serde(untagged)]
#[wire(view = RefAdjacentView)]
enum RefAdjacent {
    Adjacent(Adjacent),
}
#[derive(Debug, Serialize, Deserialize, WireModel)]
#[serde(untagged)]
#[wire(view = RefParentView)]
enum RefParent {
    Parent(Parent),
}

fn source_refuses<S: precision_wire_model::SourceModel>(bytes: &[u8]) {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(bytes, &memory).unwrap();
    let mut effects = 0;
    assert!(
        document
            .with_model::<S, Infallible>(&mut |_| {
                effects += 1;
                Ok(ControlFlow::Continue(()))
            })
            .is_err()
    );
    assert_eq!(effects, 0);
}
#[test]
fn seven_unit_cases_match_all_four_actual_consumption_paths() {
    for (input, expected) in [
        (
            r#"{"kind":"unit","value":{}}"#,
            [false, false, false, false],
        ),
        (
            r#"{"value":{},"kind":"unit"}"#,
            [false, false, false, false],
        ),
        (
            r#"{"kind":"unit_newtype","value":{}}"#,
            [false, false, true, true],
        ),
        (
            r#"{"value":{},"kind":"unit_newtype"}"#,
            [true, true, true, true],
        ),
        (r#"{"kind":{"unit":{}}}"#, [false, false, true, true]),
        (
            r#"{"kind":{"unit_newtype":{}},"value":null}"#,
            [false, false, true, true],
        ),
        (
            r#"{"kind":"unit_newtype","value":null}"#,
            [true, true, true, true],
        ),
    ] {
        let wrapped = format!(r#"{{"outer":"Payload","nested":{input}}}"#);
        assert_eq!(
            [
                serde_json::from_str::<Adjacent>(input).is_ok(),
                serde_json::from_str::<RefAdjacent>(input).is_ok(),
                serde_json::from_str::<Parent>(&wrapped).is_ok(),
                serde_json::from_str::<RefParent>(&wrapped).is_ok()
            ],
            expected
        );
        if expected[0] {
            source_parity::parity::<Adjacent>(
                input.as_bytes(),
                &[EmissionMode::Record, EmissionMode::Identity],
            );
        } else {
            source_refuses::<Adjacent>(input.as_bytes());
        }
        if expected[1] {
            source_parity::parity_as::<Reference<Adjacent>, RefAdjacent>(
                input.as_bytes(),
                &[EmissionMode::Record, EmissionMode::Identity],
            );
        } else {
            source_refuses::<Reference<Adjacent>>(input.as_bytes());
        }
        if expected[2] {
            source_parity::parity::<Parent>(
                wrapped.as_bytes(),
                &[EmissionMode::Record, EmissionMode::Identity],
            );
        } else {
            source_refuses::<Parent>(wrapped.as_bytes());
        }
        if expected[3] {
            source_parity::parity_as::<Reference<Parent>, RefParent>(
                wrapped.as_bytes(),
                &[EmissionMode::Record, EmissionMode::Identity],
            );
        } else {
            source_refuses::<Reference<Parent>>(wrapped.as_bytes());
        }
    }
}

fn source_has<E: std::error::Error + 'static>(
    error: &(dyn std::error::Error + 'static),
    predicate: impl Fn(&E) -> bool,
) -> bool {
    let mut current = Some(error);
    while let Some(error) = current {
        if let Some(typed) = error.downcast_ref::<E>()
            && predicate(typed)
        {
            return true;
        }
        current = error.source();
    }
    false
}

#[test]
fn content_first_acquisition_failure_precedes_the_later_tag() {
    use precision_wire_model::{
        BufferedAcquisitionError, BufferedSourceError, SourceModel, SourceNode,
        SourceObjectProvider, SourcePosition, SourceProvider, SourceVisitor, WireText,
    };
    use std::cell::Cell;

    #[derive(Debug, Default)]
    struct ContentFirst {
        acquisitions: Cell<usize>,
        tag_encounters: Cell<usize>,
        tag_reads: Cell<usize>,
    }

    impl SourceProvider for ContentFirst {
        fn visit_source_position(
            &self,
            position: SourcePosition,
            visitor: &mut SourceVisitor<'_>,
        ) -> ControlFlow<()> {
            if position.value() == 1 {
                self.tag_reads.set(self.tag_reads.get() + 1);
                visitor(SourceNode::Text(WireText::Utf8("unit")))
            } else {
                visitor(SourceNode::Null)
            }
        }
        fn visit_buffered_source_position(
            &self,
            position: SourcePosition,
            _: &mut SourceVisitor<'_>,
        ) -> Result<ControlFlow<()>, BufferedSourceError> {
            self.acquisitions.set(self.acquisitions.get() + 1);
            Err(BufferedSourceError::Acquisition(
                BufferedAcquisitionError::Unavailable { position },
            ))
        }
    }

    impl SourceObjectProvider for ContentFirst {
        fn visit_member_positions(
            &self,
            visitor: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            visitor(WireText::Utf8("value"), SourcePosition::new(0))?;
            self.tag_encounters.set(self.tag_encounters.get() + 1);
            visitor(WireText::Utf8("kind"), SourcePosition::new(1))
        }
    }

    let provider = ContentFirst::default();
    let account = precision_fixtures::SourceScratchAccount::new(u64::MAX);
    let context = precision_wire_model::SourceContext::charged(&account);
    let mut result = None;
    let _ = precision_wire_model::source_object_root(&provider, &mut |node| {
        result = Some(Adjacent::with_source(
            &precision_wire_model::ModelOperation::raw(&context),
            node,
            &mut |_| panic!("failed acquisition reached visitor"),
        ));
        ControlFlow::Break(())
    });
    assert!(matches!(
        result,
        Some(Err(AdjacentError::Acquisition(
            BufferedSourceError::Acquisition(BufferedAcquisitionError::Unavailable { .. })
        )))
    ));
    assert_eq!(provider.acquisitions.get(), 1);
    assert_eq!(provider.tag_encounters.get(), 0);
    assert_eq!(provider.tag_reads.get(), 0);
    assert_eq!(account.retained(), 0);

    let stopped = precision_wire_model::with_typed_failure_scope(|capture| {
        assert_eq!(capture.capture(), Ok(true));
        let _ = precision_wire_model::source_object_root(&provider, &mut |node| {
            assert!(matches!(
                Adjacent::with_source(
                    &precision_wire_model::ModelOperation::raw(&context),
                    node,
                    &mut |_| panic!("stopped visitor")
                ),
                Ok(Projection::Stopped)
            ));
            ControlFlow::Break(())
        });
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(
        matches!(stopped, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
    );
    assert_eq!(provider.acquisitions.get(), 1);
    assert_eq!(provider.tag_encounters.get(), 0);
    assert_eq!(provider.tag_reads.get(), 0);
    assert_eq!(account.retained(), 0);
}
fn assert_tag_object_refusals_precede_conversion(input: &str) {
    let direct = serde_json::from_str::<Adjacent>(input).unwrap_err();
    let referenced = serde_json::from_str::<RefAdjacent>(input).unwrap_err();
    let wrapped = format!(r#"{{"outer":"Payload","nested":{input}}}"#);
    let owned = serde_json::from_str::<Parent>(&wrapped).unwrap_err();
    eprintln!("tag cardinality direct={direct}; referenced={referenced}; owned={owned}");
    assert!(referenced.is_data());
    assert!(owned.to_string().contains("map with a single key"));
    assert!(!direct.to_string().contains("map with a single key"));
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(input.as_bytes(), &memory).unwrap();
    let mut effects = 0;
    let direct = document
        .with_model::<Adjacent, Infallible>(&mut |_| {
            effects += 1;
            Ok(ControlFlow::Continue(()))
        })
        .unwrap_err();
    assert!(source_has::<AdjacentErrorTag>(&direct, |cause| !matches!(
        cause,
        AdjacentErrorTag::Excess
    )));
    let acquired = document
        .with_model::<Reference<Adjacent>, Infallible>(&mut |_| {
            effects += 1;
            Ok(ControlFlow::Continue(()))
        })
        .unwrap_err();
    assert!(source_has::<BufferedAdjacentErrorTag>(
        &acquired,
        |cause| matches!(cause, BufferedAdjacentErrorTag::Excess)
    ));
    assert_eq!(effects, 0);
}
#[derive(Debug, Default)]
struct Tags {
    effects: std::cell::Cell<usize>,
}
impl precision_wire_model::SourceProvider for Tags {
    fn visit_source_position(
        &self,
        _: precision_wire_model::SourcePosition,
        visitor: &mut precision_wire_model::SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        self.effects.set(self.effects.get() + 1);
        visitor(precision_wire_model::SourceNode::Boolean(false))
    }
    fn visit_buffered_source_position(
        &self,
        position: precision_wire_model::SourcePosition,
        visitor: &mut precision_wire_model::SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::BufferedSourceError> {
        Ok(self.visit_source_position(position, visitor))
    }
}
impl precision_wire_model::SourceObjectProvider for Tags {
    fn visit_member_positions(
        &self,
        visitor: &mut dyn FnMut(
            precision_wire_model::WireText<'_>,
            precision_wire_model::SourcePosition,
        ) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        visitor(
            precision_wire_model::WireText::Utf8("small"),
            precision_wire_model::SourcePosition::new(0),
        )?;
        visitor(
            precision_wire_model::WireText::Utf8("unit"),
            precision_wire_model::SourcePosition::new(1),
        )
    }
}
impl precision_wire_model::SourceValue for Tags {
    fn visit_source_root(
        &self,
        visitor: &mut precision_wire_model::SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        precision_wire_model::source_object_root(self, visitor)
    }
    fn visit_buffered_source_root(
        &self,
        visitor: &mut precision_wire_model::SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::BufferedSourceError> {
        Ok(precision_wire_model::source_object_root(self, visitor))
    }
}
#[test]
fn acquired_tag_cardinality_precedes_first_variant_and_unit_conversion() {
    let account = precision_fixtures::SourceScratchAccount::new(4096);
    let context = precision_wire_model::SourceContext::charged(&account);
    for input in [
        r#"{"kind":{"small":0,"unit":null},"value":7}"#,
        r#"{"kind":{"unknown":null,"small":null},"value":7}"#,
        r#"{"kind":{"unit":1,"small":null},"value":7}"#,
    ] {
        assert_tag_object_refusals_precede_conversion(input);
    }
    let provider = Tags::default();
    let error = precision_wire_model::project_model_value::<
        Buffered<__BufferedAdjacentErrorTagModel>,
        _,
    >(&context, &provider, &mut |_| {
        panic!("invalid tag cannot deliver")
    })
    .unwrap_err();
    assert!(
        source_has::<BufferedAdjacentErrorTag>(&error, |cause| matches!(
            cause,
            BufferedAdjacentErrorTag::Excess
        )),
        "{error:?}, scratch refusal {:?}",
        account.refusal()
    );
    assert_eq!(provider.effects.get(), 0);
    let error = precision_wire_model::project_model_value::<
        Reference<__BufferedAdjacentErrorTagModel>,
        _,
    >(&context, &provider, &mut |_| {
        panic!("invalid tag cannot deliver")
    })
    .unwrap_err();
    assert!(
        source_has::<BufferedAdjacentErrorTag>(&error, |cause| matches!(
            cause,
            BufferedAdjacentErrorTag::Excess
        )),
        "{error:?}, scratch refusal {:?}",
        account.refusal()
    );
    assert_eq!(provider.effects.get(), 0);
}

#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step under one account"
)]
#[test]
fn local_text_tag_keeps_the_original_buffered_root_outcome() {
    type DirectTag = __BufferedAdjacentErrorTagModel;
    use precision_wire_model::{
        BufferedAcquisitionError, BufferedSourceError, ReleaseToken, ScratchAccount,
        ScratchRefusal, SourceNode, SourceScratchReceipt, SourceValue, SourceVisitor, WireNode,
        WireText, try_project_local_model_value, try_project_local_model_value_with_buffered_text,
    };
    use std::convert::Infallible;

    #[derive(Debug)]
    struct TagAccount {
        backing: precision_fixtures::SourceScratchAccount,
        shared: bool,
    }

    impl ScratchAccount for TagAccount {
        fn can_share_local_acquisition(&self) -> bool {
            self.shared
        }

        fn local_source_checkpoint(&self) -> Option<ControlFlow<()>> {
            Some(ControlFlow::Continue(()))
        }

        fn reserve(&self, count: u64, bytes: u64) -> Result<SourceScratchReceipt, ScratchRefusal> {
            self.backing.reserve(count, bytes)
        }

        fn release(&self, token: ReleaseToken, count: u64, bytes: u64) {
            self.backing.release(token, count, bytes);
        }

        fn admit_entries(&self, count: u64) -> Result<(), ScratchRefusal> {
            self.backing.admit_entries(count)
        }
    }

    #[derive(Clone, Copy, Debug)]
    enum Ending {
        Complete,
        Zero,
        Repeat,
        Refuse,
    }

    #[derive(Debug)]
    struct TextTag(&'static str, Ending);

    impl SourceValue for TextTag {
        fn visit_source_root(&self, visit: &mut SourceVisitor<'_>) -> ControlFlow<()> {
            let mut deliver = || visit(SourceNode::Text(WireText::Utf8(self.0)));
            match self.1 {
                Ending::Complete | Ending::Refuse => deliver(),
                Ending::Zero => ControlFlow::Continue(()),
                Ending::Repeat => {
                    let _ = deliver();
                    deliver()
                }
            }
        }

        fn visit_buffered_source_root(
            &self,
            visit: &mut SourceVisitor<'_>,
        ) -> Result<ControlFlow<()>, BufferedSourceError> {
            match self.1 {
                Ending::Refuse => {
                    let _ = self.visit_source_root(visit);
                    Err(BufferedSourceError::Acquisition(
                        BufferedAcquisitionError::UnacquiredNode,
                    ))
                }
                _ => Ok(self.visit_source_root(visit)),
            }
        }
    }

    type Tag = Buffered<__BufferedAdjacentErrorTagModel>;
    for shared in [false, true] {
        for (text, ending) in [
            ("small", Ending::Complete),
            ("small", Ending::Zero),
            ("small", Ending::Repeat),
            ("small", Ending::Refuse),
            ("unknown", Ending::Refuse),
        ] {
            let source = TextTag(text, ending);
            let account = TagAccount {
                backing: precision_fixtures::SourceScratchAccount::new(16384),
                shared,
            };
            let context = precision_wire_model::SourceContext::charged(&account);
            let mut original = None;
            let expected = try_project_local_model_value::<Tag, _, Infallible>(
                &context,
                &source,
                &mut |value| {
                    Ok(value.visit_root(&mut |node| {
                        let WireNode::Unsigned(ordinal) = node else {
                            panic!("invalid tag value");
                        };
                        original = Some(ordinal);
                        ControlFlow::Continue(())
                    }))
                },
            );
            let mut selected = None;
            let actual = try_project_local_model_value_with_buffered_text::<Tag, _, Infallible>(
                &context,
                &source,
                &mut |_| panic!("acquired text entered the ordinary model"),
                __BufferedAdjacentErrorTagModel::project_buffered_text,
                __BufferedAdjacentErrorTagModel::buffered_text_workspace,
                &mut |ordinal| {
                    selected = Some(ordinal);
                    Ok(ControlFlow::Continue(()))
                },
            );
            assert_eq!(format!("{actual:?}"), format!("{expected:?}"));
            if matches!(ending, Ending::Complete) {
                assert!(matches!(
                    actual,
                    Ok(precision_wire_model::Projection::Completed)
                ));
                assert!(selected.is_some());
            } else {
                assert!(actual.is_err());
            }
            assert_eq!(selected, original);
            assert_eq!(account.backing.retained(), 0);
        }
    }

    for (text, ending) in [
        ("small", Ending::Complete),
        ("small", Ending::Zero),
        ("small", Ending::Repeat),
        ("unknown", Ending::Complete),
    ] {
        let source = TextTag(text, ending);
        let account = TagAccount {
            backing: precision_fixtures::SourceScratchAccount::new(16384),
            shared: true,
        };
        let context = precision_wire_model::SourceContext::charged(&account);
        let mut original = None;
        let expected = try_project_local_model_value::<DirectTag, _, Infallible>(
            &context,
            &source,
            &mut |value| {
                Ok(value.visit_root(&mut |node| {
                    let WireNode::Unsigned(ordinal) = node else {
                        panic!("invalid tag value");
                    };
                    original = Some(ordinal);
                    ControlFlow::Continue(())
                }))
            },
        );
        let mut selected = None;
        let actual = try_project_local_model_value_with_buffered_text::<DirectTag, _, Infallible>(
            &context,
            &source,
            &mut |_| panic!("direct text entered the ordinary model"),
            DirectTag::project_direct_text,
            || Ok(size_of::<precision_wire_model::BufferedText<'_, '_, '_>>() as u64),
            &mut |ordinal| {
                selected = Some(ordinal);
                Ok(ControlFlow::Continue(()))
            },
        );
        assert_eq!(format!("{actual:?}"), format!("{expected:?}"));
        assert_eq!(selected, original);
        assert_eq!(account.backing.retained(), 0);
    }
}

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[serde(tag = "kind", content = "value")]
#[wire(view=UnitFirstView)]
#[wire_source(error=UnitFirstError,buffered_error=UnitFirstBufferedError)]
enum UnitFirst {
    A,
    AUnit { value: u16 },
    Tag,
}
#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[serde(tag = "kind", content = "value")]
#[wire(view=NamedFirstView)]
#[wire_source(error=NamedFirstError,buffered_error=NamedFirstBufferedError)]
enum NamedFirst {
    AUnit { value: u16 },
    A,
    Tag,
}
#[test]
fn original_variant_names_cannot_collide_with_generated_payload_roles() {
    for bytes in [
        br#"{"kind":"A"}"#.as_slice(),
        br#"{"kind":"AUnit","value":{"value":7}}"#,
        br#"{"kind":"Tag"}"#,
    ] {
        source_parity::parity::<UnitFirst>(bytes, &[EmissionMode::Record, EmissionMode::Identity]);
        source_parity::parity::<NamedFirst>(bytes, &[EmissionMode::Record, EmissionMode::Identity]);
    }
}

#[derive(Debug, Deserialize, Serialize, WireSource)]
#[wire_source(error=IndexedFieldError,buffered_error=IndexedBufferedFieldError)]
struct IndexedFields {
    value: u16,
}
#[derive(Debug, Default)]
struct FieldProvider {
    reads: std::cell::Cell<[usize; 2]>,
    broken: bool,
}
impl precision_wire_model::SourceProvider for FieldProvider {
    fn visit_source_position(
        &self,
        position: precision_wire_model::SourcePosition,
        visitor: &mut precision_wire_model::SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        let index = position.value();
        let mut reads = self.reads.get();
        reads[index] += 1;
        self.reads.set(reads);
        if self.broken {
            ControlFlow::Continue(())
        } else {
            visitor(precision_wire_model::SourceNode::Number("7"))
        }
    }
}
impl precision_wire_model::SourceObjectProvider for FieldProvider {
    fn visit_member_positions(
        &self,
        visitor: &mut dyn FnMut(
            precision_wire_model::WireText<'_>,
            precision_wire_model::SourcePosition,
        ) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        visitor(
            precision_wire_model::WireText::Utf8(if self.broken { "ignored" } else { "value" }),
            precision_wire_model::SourcePosition::new(0),
        )?;
        visitor(
            precision_wire_model::WireText::Utf8("value"),
            precision_wire_model::SourcePosition::new(1),
        )
    }
}
impl precision_wire_model::SourceSequenceProvider for FieldProvider {
    fn visit_element_positions(
        &self,
        visitor: &mut dyn FnMut(precision_wire_model::SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        visitor(precision_wire_model::SourcePosition::new(0))?;
        visitor(precision_wire_model::SourcePosition::new(1))
    }
}
impl precision_wire_model::SourceValue for FieldProvider {
    fn visit_source_root(
        &self,
        visitor: &mut precision_wire_model::SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        precision_wire_model::source_object_root(self, visitor)
    }
}
#[test]
fn named_input_indices_and_child_protocol_causes_survive_occurrence_first_validation() {
    use precision_wire_model::CollectionSourceError;
    let account = precision_fixtures::SourceScratchAccount::new(4096);
    let context = precision_wire_model::SourceContext::charged(&account);
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(
        br#"{"kind":"named","value":{"ignored":null,"value":"bad"}}"#,
        &memory,
    )
    .unwrap();
    let error = document
        .with_model::<Adjacent, Infallible>(&mut |_| panic!("invalid field"))
        .unwrap_err();
    assert!(source_has::<
        CollectionSourceError<AdjacentErrorPayload5Fields>,
    >(&error, |cause| matches!(
        cause,
        CollectionSourceError::Element { index: 1, .. }
    )));
    let provider = FieldProvider {
        broken: true,
        ..Default::default()
    };
    assert!(
        precision_wire_model::source_object_root(&provider, &mut |node| {
            let precision_wire_model::SourceNode::Object(object) = node else {
                panic!("object root")
            };
            let error: CollectionSourceError<std::io::Error> =
                precision_wire_model::visit_source_member_identities(
                    object,
                    &mut |name, occurrence| {
                        if matches!(name, precision_wire_model::WireText::Utf8("value")) {
                            precision_wire_model::project_model_value::<u16, _>(
                                &context,
                                &occurrence,
                                &mut |_| ControlFlow::Continue(()),
                            )
                            .map_err(|_| std::io::Error::other("child refusal"))?;
                        }
                        Ok(ControlFlow::Continue(()))
                    },
                )
                .unwrap_err();
            assert!(
                matches!(
                    error,
                    CollectionSourceError::Projection {
                        index: 1,
                        source: precision_wire_model::ProjectionError::ZeroRoot
                    }
                ),
                "{error:?}"
            );
            ControlFlow::Continue(())
        })
        .is_continue()
    );
    assert_eq!(provider.reads.get(), [0, 1]);
}
#[test]
fn value_boundary_keeps_the_occurrence_index_of_a_child_protocol_fault() {
    let account = precision_fixtures::SourceScratchAccount::new(4096);
    let context = precision_wire_model::SourceContext::charged(&account);
    let provider = FieldProvider {
        broken: true,
        ..Default::default()
    };
    let mut child_error = None;
    let outcome = precision_wire_model::source_object_root(&provider, &mut |node| {
        let precision_wire_model::SourceNode::Object(object) = node else {
            panic!("object root")
        };
        let _ = precision_wire_model::visit_source_member_identities(
            object,
            &mut |name, occurrence| {
                if matches!(name, precision_wire_model::WireText::Utf8("value")) {
                    precision_wire_model::project_model_value::<u16, _>(
                        &context,
                        &occurrence,
                        &mut |_| ControlFlow::Continue(()),
                    )
                    .map_err(|source| {
                        child_error = Some(source);
                        std::io::Error::other("child refusal")
                    })?;
                }
                Ok::<_, std::io::Error>(ControlFlow::Continue(()))
            },
        );
        ControlFlow::Continue(())
    });
    assert!(outcome.is_continue());
    assert!(
        matches!(
            child_error,
            Some(precision_wire_model::ModelProjectionError::Occurrence {
                index: 1,
                source: precision_wire_model::ProjectionError::ZeroRoot
            })
        ),
        "{child_error:?}"
    );
}
#[test]
fn duplicate_and_excess_identity_refusal_precedes_their_child_projection() {
    use precision_wire_model::CollectionSourceError;
    let account = precision_fixtures::SourceScratchAccount::new(4096);
    let context = precision_wire_model::SourceContext::charged(&account);
    let provider = FieldProvider::default();
    let error = precision_wire_model::project_model_value::<IndexedFields, _>(
        &context,
        &provider,
        &mut |_| panic!("duplicate field"),
    )
    .unwrap_err();
    assert!(
        source_has::<CollectionSourceError<IndexedFieldError>>(&error, |cause| matches!(
            cause,
            CollectionSourceError::Element {
                index: 1,
                source: IndexedFieldError::Duplicate { field: "value" }
            }
        )),
        "{error:?}, scratch refusal {:?}",
        account.refusal()
    );
    assert_eq!(provider.reads.get(), [1, 0]);
    let provider = FieldProvider::default();
    assert!(
        precision_wire_model::source_sequence_root(&provider, &mut |node| {
            let error =
                precision_fixtures::model_projection::project_model_source::<IndexedFields>(
                    &context,
                    node,
                    &mut |_| panic!("extra element"),
                )
                .unwrap_err();
            assert!(
                source_has::<CollectionSourceError<IndexedFieldError>>(&error, |cause| matches!(
                    cause,
                    CollectionSourceError::Element {
                        index: 1,
                        source: IndexedFieldError::UnexpectedElement {
                            expected_fields: 1,
                            index: 1
                        }
                    }
                )),
                "{error:?}, scratch refusal {:?}",
                account.refusal()
            );
            ControlFlow::Continue(())
        })
        .is_continue()
    );
    assert_eq!(provider.reads.get(), [1, 0]);
    assert_eq!(account.retained(), 0);
}
#[derive(Debug, Default)]
struct EmptyFields;
impl precision_wire_model::SourceProvider for EmptyFields {
    fn visit_source_position(
        &self,
        _: precision_wire_model::SourcePosition,
        _: &mut precision_wire_model::SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        panic!("empty provider has no child")
    }
}
impl precision_wire_model::SourceObjectProvider for EmptyFields {
    fn visit_member_positions(
        &self,
        _: &mut dyn FnMut(
            precision_wire_model::WireText<'_>,
            precision_wire_model::SourcePosition,
        ) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }
}
impl precision_wire_model::SourceSequenceProvider for EmptyFields {
    fn visit_element_positions(
        &self,
        _: &mut dyn FnMut(precision_wire_model::SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }
}
#[derive(Debug, bon::Builder)]
struct CallerThenNamed<'scope> {
    node: precision_wire_model::SourceNode<'scope>,
    effects: &'scope std::cell::Cell<usize>,
}
impl precision_wire_model::WireValue for CallerThenNamed<'_> {
    fn visit_root(&self, visitor: &mut precision_wire_model::NodeVisitor<'_>) -> ControlFlow<()> {
        assert!(visitor(precision_wire_model::WireNode::Null).is_break());
        let outcome = <IndexedFields as precision_wire_model::SourceModel>::with_source(
            &precision_wire_model::ModelOperation::raw(
                &::precision_wire_model::SourceContext::refusing(),
            ),
            self.node,
            &mut |_| {
                self.effects.set(self.effects.get() + 1);
                ControlFlow::Continue(())
            },
        )
        .unwrap();
        assert_eq!(outcome, Projection::Stopped);
        ControlFlow::Break(())
    }
}
#[test]
fn stopped_named_map_and_sequence_do_not_run_missing_or_normalized_delivery() {
    let effects = std::cell::Cell::new(0);
    let mut visit = |node: precision_wire_model::SourceNode<'_>| {
        let value = CallerThenNamed::builder()
            .node(node)
            .effects(&effects)
            .build();
        let error = precision_wire_model::try_project(&value, &mut |_| {
            Err::<ControlFlow<()>, _>(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "original caller",
            ))
        })
        .unwrap_err();
        let precision_wire_model::ProjectionVisitError::Visitor { source } = error else {
            panic!("original caller cause")
        };
        assert_eq!(source.kind(), std::io::ErrorKind::UnexpectedEof);
        ControlFlow::Continue(())
    };
    assert!(precision_wire_model::source_object_root(&EmptyFields, &mut visit).is_continue());
    assert!(precision_wire_model::source_sequence_root(&EmptyFields, &mut visit).is_continue());
    assert_eq!(effects.get(), 0);
}
