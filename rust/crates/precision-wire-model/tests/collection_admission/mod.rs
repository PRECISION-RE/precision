mod provider;

use std::{cell::Cell, error::Error, io, ops::ControlFlow};

use precision_fixtures::{RequestScratchAccount, SourceScratchAccount};
use precision_wire_model::{
    CollectionSourceError, Projection, ProjectionError, ScratchGrant, ScratchRefusal,
    SourceContext, SourceNode, SourceOccurrence, projection_checkpoint, source_object_root,
    source_sequence_root, visit_source_element_occurrences_in, visit_source_field_occurrences_in,
    visit_source_member_occurrences_in,
};

use provider::{Behavior, Provider};

fn visit(
    context: &SourceContext<'_>,
    provider: &Provider,
    members: bool,
    field: Option<&str>,
    visitor: &mut impl FnMut() -> Result<ControlFlow<()>, io::Error>,
) -> Result<Projection, Box<dyn Error>> {
    let mut outcome = None;
    let mut consume = |node: SourceNode<'_>| {
        outcome = Some(match (node, field) {
            (node, Some(name)) => {
                visit_source_field_occurrences_in(context, node, name, 1, &mut |_, _, node| {
                    assert!(matches!(node, SourceNode::Null));
                    visitor()
                })
                .map_err(|error| Box::new(error) as Box<dyn Error>)
            }
            (SourceNode::Object(object), None) => {
                visit_source_member_occurrences_in(context, object, &mut |_, _, node| {
                    assert!(matches!(node, SourceNode::Null));
                    visitor()
                })
                .map_err(|error| Box::new(error) as Box<dyn Error>)
            }
            (SourceNode::Sequence(sequence), None) => {
                visit_source_element_occurrences_in(context, sequence, &mut |_, node| {
                    assert!(matches!(node, SourceNode::Null));
                    visitor()
                })
                .map_err(|error| Box::new(error) as Box<dyn Error>)
            }
            _ => panic!("fixture root shape"),
        });
        ControlFlow::Continue(())
    };
    let root = if members {
        source_object_root(provider, &mut consume)
    } else {
        source_sequence_root(provider, &mut consume)
    };
    assert!(root.is_continue());
    outcome.unwrap()
}

fn has_scratch(error: &(dyn Error + 'static)) -> bool {
    let mut cause = Some(error);
    while let Some(error) = cause {
        if error.is::<ScratchRefusal>() {
            return true;
        }
        cause = error.source();
    }
    false
}

#[test]
fn every_collection_and_field_reservation_uses_the_original_account() {
    for members in [false, true] {
        for field in [None, Some("field")] {
            let account = RequestScratchAccount::builder()
                .account(SourceScratchAccount::new(u64::MAX))
                .build();
            let context = SourceContext::charged(&account);
            let sibling = context.reserve(1, 32).unwrap();
            let calls = Cell::new(0);
            let provider = Provider::default();
            assert_eq!(
                visit(&context, &provider, members, field, &mut || {
                    assert!(account.retained() > 32);
                    calls.set(calls.get() + 1);
                    Ok(ControlFlow::Continue(()))
                })
                .unwrap(),
                Projection::Completed
            );
            assert_eq!(
                calls.get(),
                if field.is_none() {
                    3
                } else if members {
                    2
                } else {
                    1
                }
            );
            assert_eq!(provider.children.get(), 3);
            let requests = account.requests();
            assert!(requests > 1);
            assert_eq!(account.retained(), 32);
            drop(sibling);
            assert_eq!(account.retained(), 0);

            for refused_request in 2..=requests {
                let account = RequestScratchAccount::builder()
                    .account(SourceScratchAccount::new(u64::MAX))
                    .refused_request(refused_request)
                    .build();
                let context = SourceContext::charged(&account);
                let sibling = context.reserve(1, 32).unwrap();
                let provider = Provider::default();
                let error = visit(&context, &provider, members, field, &mut || {
                    assert!(!account.refused(), "no effect after a refused reservation");
                    Ok(ControlFlow::Continue(()))
                })
                .unwrap_err();
                assert!(has_scratch(error.as_ref()), "{error:?}");
                assert!(account.refused());
                assert_eq!(account.requests(), refused_request);
                assert_eq!(account.retained(), 32);
                drop(error);
                drop(sibling);
                assert_eq!(account.retained(), 0);
                assert!(projection_checkpoint().unwrap().is_continue());
            }
        }
    }
}

#[test]
fn original_typed_and_protocol_causes_survive_admitted_collection_completion() {
    for members in [false, true] {
        let account = SourceScratchAccount::new(u64::MAX);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 32).unwrap();
        let provider = Provider::builder().behavior(Behavior::IgnoresStop).build();
        let mut calls = 0;
        let error = visit(&context, &provider, members, None, &mut || {
            calls += 1;
            Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "original collection cause",
            ))
        })
        .unwrap_err();
        let error = error
            .downcast_ref::<CollectionSourceError<io::Error>>()
            .unwrap();
        let CollectionSourceError::Element { index, source } = error else {
            panic!("{error:?}")
        };
        assert_eq!(*index, 0);
        assert_eq!(source.kind(), io::ErrorKind::WouldBlock);
        assert_eq!(source.to_string(), "original collection cause");
        assert_eq!(calls, 1);
        assert_eq!(provider.children.get(), 1);
        assert_eq!(account.retained(), 32);

        for (behavior, expected) in [
            (Behavior::EmptyChild, ProjectionError::ZeroRoot),
            (Behavior::UnexplainedStop, ProjectionError::ProducerStopped),
        ] {
            let provider = Provider::builder().behavior(behavior).build();
            let error = visit(&context, &provider, members, None, &mut || {
                panic!("no valid child")
            })
            .unwrap_err();
            let error = error
                .downcast_ref::<CollectionSourceError<io::Error>>()
                .unwrap();
            match error {
                CollectionSourceError::Projection { index, source } => {
                    assert_eq!(*index, 0);
                    assert_eq!(*source, expected);
                }
                CollectionSourceError::Producer(source) => assert_eq!(*source, expected),
                CollectionSourceError::Element { .. } => panic!("{error:?}"),
            }
            assert_eq!(account.retained(), 32);
        }
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }
}

#[test]
fn field_absence_duplicates_stop_and_unwind_release_the_same_account() {
    for members in [false, true] {
        let account = SourceScratchAccount::new(u64::MAX);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 32).unwrap();
        let provider = Provider::default();
        let mut calls = 0;
        assert_eq!(
            visit(&context, &provider, members, None, &mut || {
                calls += 1;
                Ok(ControlFlow::Break(()))
            })
            .unwrap(),
            Projection::Stopped
        );
        assert_eq!(calls, 1);
        assert_eq!(provider.children.get(), 1);
        let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = visit(&context, &provider, members, Some("field"), &mut || {
                std::panic::panic_any(43_u32)
            });
        }))
        .unwrap_err();
        assert_eq!(panic.downcast_ref::<u32>(), Some(&43));
        assert_eq!(account.retained(), 32);
        assert!(projection_checkpoint().unwrap().is_continue());
        assert_eq!(
            visit(&context, &provider, members, None, &mut || {
                Ok(ControlFlow::Continue(()))
            })
            .unwrap(),
            Projection::Completed
        );
        if members {
            assert_eq!(
                visit(&context, &provider, true, Some("absent"), &mut || {
                    panic!("absent field")
                })
                .unwrap(),
                Projection::Completed
            );
        }
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }
}

#[test]
fn concrete_consumer_environment_is_admitted_before_the_producer_runs() {
    let account = SourceScratchAccount::new(1024);
    let context = SourceContext::charged(&account);
    let sibling = context.reserve(1, 32).unwrap();
    let provider = Provider::default();
    let payload = [7_u8; 4096];
    assert!(
        source_sequence_root(&provider, &mut |node| {
            let SourceNode::Sequence(sequence) = node else {
                panic!("sequence")
            };
            let mut visitor = move |_, _: SourceNode<'_>| {
                assert_eq!(std::hint::black_box(&payload)[0], 7);
                Ok::<_, io::Error>(ControlFlow::Continue(()))
            };
            assert!(size_of_val(&visitor) >= 4096);
            let error =
                visit_source_element_occurrences_in(&context, sequence, &mut visitor).unwrap_err();
            assert!(has_scratch(&error));
            assert_eq!(
                account.refusal(),
                Some((
                    32,
                    (size_of_val(&visitor) + size_of::<ScratchGrant<'_>>()) as u64
                ))
            );
            ControlFlow::Continue(())
        })
        .is_continue()
    );
    assert_eq!(provider.productions.get(), 0);
    assert_eq!(provider.children.get(), 0);
    assert_eq!(account.retained(), 32);
    drop(sibling);
    assert_eq!(account.retained(), 0);
}

#[test]
fn declared_field_consumer_environment_is_admitted_before_any_replay() {
    for members in [false, true] {
        let account = SourceScratchAccount::new(1024);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 32).unwrap();
        let provider = Provider::default();
        let payload = [7_u8; 4096];
        let mut consume = |node: SourceNode<'_>| {
            let mut visitor = move |_: usize, _: SourceOccurrence<'_>, _: SourceNode<'_>| {
                assert_eq!(std::hint::black_box(&payload)[0], 7);
                Ok::<_, io::Error>(ControlFlow::Continue(()))
            };
            assert!(size_of_val(&visitor) >= 4096);
            let error = visit_source_field_occurrences_in(&context, node, "field", 1, &mut visitor)
                .unwrap_err();
            assert!(has_scratch(&error));
            assert_eq!(
                account.refusal(),
                Some((
                    32,
                    (size_of_val(&visitor) + size_of::<ScratchGrant<'_>>()) as u64
                ))
            );
            ControlFlow::Continue(())
        };
        let root = if members {
            source_object_root(&provider, &mut consume)
        } else {
            source_sequence_root(&provider, &mut consume)
        };
        assert!(root.is_continue());
        assert_eq!(provider.productions.get(), 0);
        assert_eq!(provider.children.get(), 0);
        assert_eq!(account.retained(), 32);
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }
}
