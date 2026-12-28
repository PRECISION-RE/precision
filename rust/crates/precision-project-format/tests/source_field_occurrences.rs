//! Declared source field replay preserves positional forms, original causes and callback scopes.

#![cfg(test)]
#![forbid(unsafe_code)]

use std::{io, ops::ControlFlow};

use precision_project_format::SourceDocument;
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{
    CollectionSourceError, Projection, SourceContext, SourceFieldVisitError, SourceNode,
    SourceOccurrence, SourceShape, SourceShapeError, construct_model_value, source_integer,
    visit_source_field_occurrences,
};

fn replay_field(
    bytes: &[u8],
    name: &str,
    position: usize,
    visitor: &mut (
             impl FnMut(
        &SourceContext<'_>,
        SourceOccurrence<'_>,
        SourceNode<'_>,
    ) -> Result<ControlFlow<()>, io::Error>
             + ?Sized
         ),
) -> Result<Projection, SourceFieldVisitError<io::Error>> {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let document = SourceDocument::parse(bytes, &memory).unwrap();
    let mut selected = None;
    let mut roots = 0;
    let projected = document
        .project(&mut |context, root| {
            roots += 1;
            let outcome =
                visit_source_field_occurrences(root, name, position, &mut |_, occurrence, node| {
                    visitor(context, occurrence, node)
                });
            let flow = if matches!(&outcome, Ok(Projection::Completed)) {
                ControlFlow::Continue(())
            } else {
                ControlFlow::Break(())
            };
            selected = Some(outcome);
            flow
        })
        .unwrap();
    assert_eq!(roots, 1);
    let selected = selected.unwrap();
    assert_eq!(
        projected,
        if matches!(&selected, Ok(Projection::Completed)) {
            Projection::Completed
        } else {
            Projection::Stopped
        }
    );
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
    selected
}

#[test]
fn names_escaped_names_and_positional_fields_deliver_the_same_scoped_occurrence() {
    for bytes in [
        br#"{"before":1,"field":2,"after":3}"#.as_slice(),
        br#"{"before":1,"fie\u006cd":2,"after":3}"#,
        br"[1,2,3]",
    ] {
        let mut values = Vec::new();
        assert_eq!(
            replay_field(bytes, "field", 1, &mut |context, occurrence, node| {
                let ControlFlow::Continue(value) =
                    construct_model_value::<u64, _>(context, &occurrence).unwrap()
                else {
                    panic!("valid field construction stopped");
                };
                assert_eq!(source_integer::<u64>(node).unwrap(), value);
                let grant = context.reserve(1, 64).unwrap();
                values.push(value);
                drop(grant);
                Ok(ControlFlow::Continue(()))
            })
            .unwrap(),
            Projection::Completed
        );
        assert_eq!(values, [2]);
    }
}

#[test]
fn named_duplicates_remain_occurrences_and_a_stop_prevents_the_next_callback() {
    for (stop, expected) in [(false, Projection::Completed), (true, Projection::Stopped)] {
        let mut visits = 0;
        assert_eq!(
            replay_field(br#"{"field":1,"field":2}"#, "field", 0, &mut |_, _, _| {
                visits += 1;
                Ok(if stop {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                })
            })
            .unwrap(),
            expected
        );
        assert_eq!(visits, if stop { 1 } else { 2 });
    }
}

#[test]
fn absent_default_tail_and_extreme_positions_do_not_deliver_another_field() {
    for (bytes, position) in [
        (br#"{"other":1}"#.as_slice(), 0),
        (br"[1]", 1),
        (br"[1,2]", usize::MAX),
    ] {
        let mut visits = 0;
        assert_eq!(
            replay_field(bytes, "field", position, &mut |_, _, _| {
                visits += 1;
                Ok(ControlFlow::Continue(()))
            })
            .unwrap(),
            Projection::Completed
        );
        assert_eq!(visits, 0);
    }
}

#[test]
fn original_indexed_consumer_cause_survives_without_a_later_field_effect() {
    let mut visits = 0;
    let failure = replay_field(
        br#"{"other":0,"field":1,"field":2}"#,
        "field",
        1,
        &mut |_, _, _| {
            visits += 1;
            let cause = String::from_utf8(vec![0xff]).unwrap_err();
            Err(io::Error::new(io::ErrorKind::InvalidData, cause))
        },
    )
    .unwrap_err();
    let SourceFieldVisitError::Occurrences(CollectionSourceError::Element { index: 1, source }) =
        failure
    else {
        panic!("original named-field occurrence and cause: {failure:?}")
    };
    assert_eq!(source.kind(), io::ErrorKind::InvalidData);
    assert_eq!(
        source
            .get_ref()
            .unwrap()
            .downcast_ref::<std::string::FromUtf8Error>()
            .unwrap()
            .as_bytes(),
        &[0xff]
    );
    assert_eq!(visits, 1);
}

#[test]
fn every_nonstruct_root_preserves_its_actual_shape_and_has_no_callback() {
    for (bytes, found) in [
        (b"null".as_slice(), SourceShape::Null),
        (b"true", SourceShape::Boolean),
        (b"7", SourceShape::Number),
        (br#""text""#, SourceShape::Text),
    ] {
        let failure = replay_field(bytes, "field", 0, &mut |_, _, _| {
            panic!("a nonstruct root cannot supply a declared field")
        })
        .unwrap_err();
        let SourceFieldVisitError::Shape(SourceShapeError::MismatchChoices {
            expected,
            found: actual,
        }) = failure
        else {
            panic!("original struct shape: {failure:?}")
        };
        assert_eq!(expected, [SourceShape::Object, SourceShape::Sequence]);
        assert_eq!(actual, found);
    }
}
