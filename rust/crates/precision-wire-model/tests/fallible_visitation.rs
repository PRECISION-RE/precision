//! Composite callbacks retain the first typed cause and stop every later effect.
#![forbid(unsafe_code)]
#![cfg(test)]
use precision_wire_model::{
    CharacterVisitor, MemberVisitor, NodeVisitor, Projection, ProjectionError,
    ProjectionVisitError, WireCharacters, WireNode, WireObject, WireSequence, WireText, WireValue,
    project, try_visit_characters, try_visit_elements, try_visit_members, try_visit_text,
};
use std::{convert::Infallible, ops::ControlFlow};
#[derive(Debug)]
struct Zero;
impl WireValue for Zero {
    fn visit_root(&self, _: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }
}
#[derive(Debug, Clone, Copy)]
enum Timing {
    Healthy,
    Before,
    After,
    IgnoreStop,
    UnexpectedStop,
    Unwind,
}
#[derive(Debug)]
struct Producer(Timing);
impl Producer {
    fn run(&self, visit: &mut dyn FnMut() -> ControlFlow<()>) -> ControlFlow<()> {
        if matches!(self.0, Timing::Before) {
            assert_eq!(
                project(&Zero, &mut |_| ControlFlow::Continue(())),
                Err(ProjectionError::ZeroRoot)
            );
        }
        if matches!(self.0, Timing::UnexpectedStop) {
            return ControlFlow::Break(());
        }
        let flow = visit();
        match self.0 {
            Timing::After => {
                assert_eq!(
                    project(&Zero, &mut |_| ControlFlow::Continue(())),
                    Ok(Projection::Stopped)
                );
            }
            Timing::IgnoreStop => {
                let _ = visit();
                return ControlFlow::Continue(());
            }
            Timing::Unwind => panic!("composite producer unwind"),
            Timing::Healthy | Timing::Before | Timing::UnexpectedStop => {}
        }
        flow
    }
}
impl WireSequence for Producer {
    fn visit_elements(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        self.run(&mut || visitor(WireNode::Unsigned(7)))
    }
}
impl WireObject for Producer {
    fn visit_members(&self, visitor: &mut MemberVisitor<'_>) -> ControlFlow<()> {
        self.run(&mut || visitor(WireText::Utf8("a"), WireNode::Unsigned(7)))
    }
}
impl WireCharacters for Producer {
    fn utf8_len(&self) -> usize {
        1
    }
    fn visit_characters(&self, visitor: &mut CharacterVisitor<'_>) -> ControlFlow<()> {
        self.run(&mut || visitor('a'))
    }
}
#[derive(Debug, Clone, Copy)]
enum Entrance {
    Elements,
    Members,
    Characters,
    Text,
}
fn visit<E: std::error::Error + 'static>(
    entrance: Entrance,
    producer: &Producer,
    visitor: &mut impl FnMut() -> Result<ControlFlow<()>, E>,
) -> Result<Projection, ProjectionVisitError<E>> {
    match entrance {
        Entrance::Elements => try_visit_elements(producer, &mut |_| visitor()),
        Entrance::Members => try_visit_members(producer, &mut |_, _| visitor()),
        Entrance::Characters => try_visit_characters(producer, &mut |_| visitor()),
        Entrance::Text => try_visit_text(WireText::Characters(producer), &mut |_| visitor()),
    }
}
const ENTRANCES: [Entrance; 4] = [
    Entrance::Elements,
    Entrance::Members,
    Entrance::Characters,
    Entrance::Text,
];
fn caller_error() -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::UnexpectedEof,
        String::from_utf8(vec![0xff]).unwrap_err(),
    )
}
#[test]
fn original_composite_caller_cause_spans_producer_return_on_every_entrance() {
    for entrance in ENTRANCES {
        let mut effects = 0;
        let error = visit(entrance, &Producer(Timing::After), &mut || {
            effects += 1;
            Err(caller_error())
        })
        .unwrap_err();
        let ProjectionVisitError::Visitor { source } = error else {
            panic!("original caller: {error:?}")
        };
        assert_eq!(source.kind(), std::io::ErrorKind::UnexpectedEof);
        assert_eq!(
            source
                .get_ref()
                .unwrap()
                .downcast_ref::<std::string::FromUtf8Error>()
                .unwrap()
                .as_bytes(),
            &[0xff]
        );
        assert_eq!(effects, 1);
        assert_eq!(
            visit(entrance, &Producer(Timing::Healthy), &mut || Ok::<
                _,
                Infallible,
            >(
                ControlFlow::Continue(())
            ))
            .unwrap(),
            Projection::Completed
        );
    }
}
#[test]
fn earlier_protocol_blocks_callbacks_and_does_not_leak_to_a_fresh_visit() {
    for entrance in ENTRANCES {
        let mut effects = 0;
        let error = visit(entrance, &Producer(Timing::Before), &mut || {
            effects += 1;
            Err(caller_error())
        })
        .unwrap_err();
        assert!(matches!(
            error,
            ProjectionVisitError::Projection {
                source: ProjectionError::ZeroRoot
            }
        ));
        assert_eq!(effects, 0);
        assert_eq!(
            visit(entrance, &Producer(Timing::Healthy), &mut || Ok::<
                _,
                Infallible,
            >(
                ControlFlow::Continue(())
            ))
            .unwrap(),
            Projection::Completed
        );
    }
}
#[test]
fn local_stop_ignored_stop_and_unexplained_stop_remain_distinct() {
    for entrance in ENTRANCES {
        assert_eq!(
            visit(entrance, &Producer(Timing::Healthy), &mut || Ok::<
                _,
                Infallible,
            >(
                ControlFlow::Break(())
            ))
            .unwrap(),
            Projection::Stopped
        );
        let mut effects = 0;
        let error = visit(entrance, &Producer(Timing::IgnoreStop), &mut || {
            effects += 1;
            Ok::<_, Infallible>(ControlFlow::Break(()))
        })
        .unwrap_err();
        assert!(matches!(
            error,
            ProjectionVisitError::Projection {
                source: ProjectionError::ContinueAfterStop
            }
        ));
        assert_eq!(effects, 1);
        assert!(matches!(
            visit(entrance, &Producer(Timing::UnexpectedStop), &mut || Ok::<
                _,
                Infallible,
            >(
                ControlFlow::Continue(())
            )),
            Err(ProjectionVisitError::Projection {
                source: ProjectionError::ProducerStopped
            })
        ));
    }
}
#[test]
fn caught_composite_unwind_releases_typed_stop_for_fresh_reuse() {
    for entrance in ENTRANCES {
        assert!(
            std::panic::catch_unwind(|| {
                let _ = visit(entrance, &Producer(Timing::Unwind), &mut || {
                    Err::<ControlFlow<()>, _>(caller_error())
                });
            })
            .is_err()
        );
        assert_eq!(
            visit(entrance, &Producer(Timing::Healthy), &mut || Ok::<
                _,
                Infallible,
            >(
                ControlFlow::Continue(())
            ))
            .unwrap(),
            Projection::Completed
        );
    }
}

#[test]
fn empty_multiple_and_live_parent_visits_preserve_local_stop_and_reentry() {
    assert_eq!(
        try_visit_elements(&Vec::<u8>::new(), &mut |_| Ok::<_, Infallible>(
            ControlFlow::Continue(())
        ))
        .unwrap(),
        Projection::Completed
    );
    let mut seen = Vec::new();
    assert_eq!(
        try_visit_elements(&vec![1_u8, 2, 3], &mut |node| {
            let WireNode::Unsigned(value) = node else {
                panic!("integer element")
            };
            seen.push(value);
            Ok::<_, Infallible>(ControlFlow::Continue(()))
        })
        .unwrap(),
        Projection::Completed
    );
    assert_eq!(seen, [1, 2, 3]);
    for entrance in ENTRANCES {
        let mut effects = 0;
        let error = precision_wire_model::try_project(&1_u8, &mut |_| {
            visit(entrance, &Producer(Timing::After), &mut || {
                effects += 1;
                assert_eq!(
                    project(&7_u8, &mut |_| ControlFlow::Continue(())).unwrap(),
                    Projection::Completed
                );
                Err(caller_error())
            })?;
            Ok::<_, ProjectionVisitError<std::io::Error>>(ControlFlow::Continue(()))
        })
        .unwrap_err();
        let ProjectionVisitError::Visitor {
            source: ProjectionVisitError::Visitor { source },
        } = error
        else {
            panic!("original nested cause: {error:?}")
        };
        assert_eq!(source.kind(), std::io::ErrorKind::UnexpectedEof);
        assert_eq!(effects, 1);
        assert_eq!(
            project(&7_u8, &mut |_| ControlFlow::Continue(())).unwrap(),
            Projection::Completed
        );
    }
}
