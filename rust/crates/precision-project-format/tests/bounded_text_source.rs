//! Borrowed bounded text preserves the model's decoded Unicode predicates.
#![forbid(unsafe_code)]
#![cfg(test)]
use precision_bounded_text::{
    BoundedText, BoundedTextSourceError, TextKind, TextShape, TextValueError,
};
use precision_project_format::{EmissionMode, ModelSourceError, SourceDocument};
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{ResourceBound, ResourceBounds};
use precision_wire_model::{
    CharacterVisitor, SourceNode, WireCharacters, WireText, project_model_source,
};
use std::convert::Infallible;
use std::ops::ControlFlow;

#[path = "support/source_parity.rs"]
mod source_parity;

struct Line;
impl TextKind for Line {
    const LABEL: &'static str = "source test line";
    const MAX_BYTES: usize = 8;
    const SHAPE: TextShape = TextShape::SingleLine;
}
struct Block;
impl TextKind for Block {
    const LABEL: &'static str = "source test block";
    const MAX_BYTES: usize = 16;
    const SHAPE: TextShape = TextShape::MultiLine;
}

fn parity<K: TextKind>(text: &str) {
    let expected = BoundedText::<K>::new(text);
    let bytes = serde_json::to_vec(text).unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(&bytes, &memory).unwrap();
    let mut effects = 0;
    let actual = document.with_model::<BoundedText<K>, Infallible>(&mut |_| {
        effects += 1;
        Ok(ControlFlow::Continue(()))
    });
    match (expected, actual) {
        (Ok(_), Ok(_)) => {
            assert_eq!(effects, 1);
            source_parity::parity::<BoundedText<K>>(
                &bytes,
                &[EmissionMode::Record, EmissionMode::Identity],
            );
        }
        (
            Err(expected),
            Err(ModelSourceError::Domain {
                source: BoundedTextSourceError::Validation(actual),
            }),
        ) => {
            assert_eq!(effects, 0);
            assert_eq!(actual, expected);
        }
        (expected, actual) => panic!("decoded text stage differs: {expected:?} {actual:?}"),
    }
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn actual_unicode_byte_control_and_trim_predicates_are_shared() {
    for text in [
        "",
        "plain",
        "a b",
        "éééé",
        "ééééé",
        "a\nb",
        "a\tb",
        "a\r\nb",
        "\u{0} x",
        " x\u{0}",
        "\u{2003}x",
        "x\u{a0}",
        "\u{feff}x",
        "x\u{200b}",
        "a🦀b",
    ] {
        parity::<Line>(text);
        parity::<Block>(text);
    }
    source_parity::parity::<precision_claims::ProducerName>(
        br#""native-\u00e9""#,
        &[EmissionMode::Record, EmissionMode::Identity],
    );
}

#[derive(Debug)]
struct Untraversed(usize);
impl WireCharacters for Untraversed {
    fn utf8_len(&self) -> usize {
        self.0
    }
    fn visit_characters(&self, _: &mut CharacterVisitor<'_>) -> ControlFlow<()> {
        panic!("length refusal precedes character traversal")
    }
}

#[test]
fn complete_empty_and_oversized_lengths_refuse_before_character_iteration() {
    let account = precision_fixtures::SourceScratchAccount::new(u64::MAX);
    let context = precision_wire_model::SourceContext::charged(&account);
    for bytes in [0, usize::MAX] {
        let text = Untraversed(bytes);
        let error = project_model_source::<BoundedText<Line>>(
            prepare_text_model(&context),
            SourceNode::Text(WireText::Characters(&text)),
            &mut |_| panic!("invalid length reached consumer"),
        )
        .unwrap_err();
        match error {
            precision_wire_model::ModelProjectionError::Domain {
                source: BoundedTextSourceError::Validation(TextValueError::Empty { .. }),
            } if bytes == 0 => {}
            precision_wire_model::ModelProjectionError::Domain {
                source:
                    BoundedTextSourceError::Validation(TextValueError::TooLong {
                        max_bytes: 8,
                        actual_bytes,
                        ..
                    }),
            } if actual_bytes == bytes => {}
            error => panic!("wrong length stage: {error:?}"),
        }
    }
}

#[derive(Debug)]
struct Interrupted;
impl WireCharacters for Interrupted {
    fn utf8_len(&self) -> usize {
        1
    }
    fn visit_characters(&self, visitor: &mut CharacterVisitor<'_>) -> ControlFlow<()> {
        visitor('x')?;
        ControlFlow::Break(())
    }
}

#[test]
fn unexplained_character_stop_has_its_own_typed_failure() {
    let account = precision_fixtures::SourceScratchAccount::new(u64::MAX);
    let context = precision_wire_model::SourceContext::charged(&account);
    let direct = <BoundedText<Line> as precision_wire_model::SourceModel>::with_source(
        &precision_wire_model::ModelOperation::raw(&context),
        SourceNode::Text(WireText::Characters(&Interrupted)),
        &mut |_| panic!("incomplete source reached sink"),
    )
    .unwrap_err();
    assert!(matches!(direct, BoundedTextSourceError::ProducerStopped));
    let error = project_model_source::<BoundedText<Line>>(
        prepare_text_model(&context),
        SourceNode::Text(WireText::Characters(&Interrupted)),
        &mut |_| panic!("incomplete source reached sink"),
    )
    .unwrap_err();
    eprintln!("bounded text producer failure: {error:?}");
    assert!(matches!(
        error,
        precision_wire_model::ModelProjectionError::Protocol {
            source: precision_wire_model::ProjectionError::ProducerStopped
        }
    ));
}

fn prepare_text_model<'context, 'account, 'source>(
    context: &'context precision_wire_model::SourceContext<'account>,
) -> precision_wire_model::ModelProjectionBootstrap<
    'context,
    'account,
    SourceNode<'source>,
    BoundedTextSourceError,
    precision_wire_model::DirectModelSource,
    BoundedText<Line>,
> {
    let ControlFlow::Continue(bytes) =
        precision_wire_model::model_source_factory_bytes::<BoundedText<Line>>().unwrap()
    else {
        panic!("text model factory stopped");
    };
    let factory = context.reserve(1, bytes).unwrap();
    let ControlFlow::Continue(bootstrap) =
        precision_wire_model::prepare_model_source::<BoundedText<Line>>(context).unwrap()
    else {
        panic!("text model preparation stopped");
    };
    drop(factory);
    bootstrap
}

#[test]
fn owned_text_rejects_inconsistent_utf8_delivery_with_its_original_account() {
    use precision_wire_model::{ModelOperation, SourceConstruction, SourceContext};

    #[derive(Debug)]
    struct Characters {
        declared: usize,
        delivered: &'static str,
    }

    impl WireCharacters for Characters {
        fn utf8_len(&self) -> usize {
            self.declared
        }

        fn visit_characters(&self, visitor: &mut CharacterVisitor<'_>) -> ControlFlow<()> {
            for character in self.delivered.chars() {
                visitor(character)?;
            }
            ControlFlow::Continue(())
        }
    }

    let account = precision_fixtures::SourceScratchAccount::new(u64::MAX);
    let context = SourceContext::charged(&account);
    let operation = ModelOperation::raw(&context);
    let sibling = context.reserve(1, 1).unwrap();
    for (declared, delivered) in [(1, "é"), (2, "x")] {
        let characters = Characters {
            declared,
            delivered,
        };
        let source = SourceNode::Text(WireText::Characters(&characters));
        let failure = BoundedText::<Line>::construct_direct(&operation, source).unwrap_err();
        assert!(
            matches!(failure, BoundedTextSourceError::ProducerLength { expected, observed }
            if expected == declared && observed == delivered.len())
        );
        assert_eq!(account.retained(), 1);
    }
    drop(sibling);
    assert_eq!(account.retained(), 0);
}

#[test]
fn huge_escaped_text_retains_only_exact_borrowed_label_and_measure() {
    let bytes = format!(r#""{}""#, r"\u0061".repeat(100_000));
    let mut bounds = ResourceBounds::default();
    bounds.set_limit(ResourceBound::PassMemory, 4096);
    let memory = ScopedMemory::new(&bounds);
    let mut failure = None;
    let measured = allocation_counter::measure(|| {
        let document = SourceDocument::parse(bytes.as_bytes(), &memory).unwrap();
        failure = Some(
            document
                .with_model::<BoundedText<Line>, Infallible>(&mut |_| {
                    panic!("oversized value reached sink")
                })
                .unwrap_err(),
        );
    });
    assert!(
        matches!(
            failure,
            Some(ModelSourceError::Domain {
                source: BoundedTextSourceError::Validation(TextValueError::TooLong {
                    label: std::borrow::Cow::Borrowed("source test line"),
                    max_bytes: 8,
                    actual_bytes: 100_000
                })
            })
        ),
        "{failure:?}"
    );
    assert!(
        measured.bytes_max <= bounds.limit(ResourceBound::PassMemory),
        "requested/Layout peak {measured:?}"
    );
    assert_eq!(memory.retained_bytes(), 0);
    eprintln!(
        "bounded source text requested/Layout peak {} bytes",
        measured.bytes_max
    );
}
