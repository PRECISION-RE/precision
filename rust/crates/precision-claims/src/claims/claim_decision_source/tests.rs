use std::ops::ControlFlow;

use precision_wire_model::{
    CanonicalSequence, ScratchGrant, SourceContext, SourceNode, source_object_root,
};

use super::{ClaimDecisionSourceError, Seen, validate};
use crate::ClaimId;
use crate::test_support::{EmptySourceObject, ScratchLedger};

#[derive(Debug)]
struct InvalidConflict;

impl precision_wire_model::SourceProvider for InvalidConflict {
    fn visit_source_position(
        &self,
        _: precision_wire_model::SourcePosition,
        visitor: &mut precision_wire_model::SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        visitor(SourceNode::Null)
    }
}

impl precision_wire_model::SourceObjectProvider for InvalidConflict {
    fn visit_member_positions(
        &self,
        visitor: &mut dyn FnMut(
            precision_wire_model::WireText<'_>,
            precision_wire_model::SourcePosition,
        ) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        visitor(
            precision_wire_model::WireText::Utf8("conflict"),
            precision_wire_model::SourcePosition::new(0),
        )
    }
}

#[test]
fn nested_decision_replay_keeps_the_member_failure() {
    for represented in [false, true] {
        let ledger = ScratchLedger::default();
        let context = SourceContext::charged(&ledger);
        let sibling = context.reserve(1, 1).unwrap();
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            let mut failure = None;
            let _ = source_object_root(&InvalidConflict, &mut |node| {
                let SourceNode::Object(object) = node else {
                    panic!("decision object")
                };
                let view = super::ClaimDecisionSource {
                    context,
                    object,
                    capture,
                    failure: std::cell::RefCell::default(),
                    membership: [const { std::cell::Cell::new(None) }; super::MEMBER_COUNT],
                };
                let projection = precision_wire_model::project(&view, &mut |root| {
                    let precision_wire_model::WireNode::Object(object) = root else {
                        panic!("decision view")
                    };
                    if represented {
                        object.visit_represented_members(&mut |_, value| {
                            assert!(matches!(
                                precision_wire_model::project(value, &mut |_| panic!(
                                    "invalid represented member was delivered"
                                )),
                                Ok(precision_wire_model::Projection::Stopped)
                            ));
                            ControlFlow::Break(())
                        })
                    } else {
                        object.visit_members(&mut |_, _| panic!("invalid member was delivered"))
                    }
                });
                assert!(matches!(
                    projection,
                    Ok(precision_wire_model::Projection::Stopped)
                ));
                failure = view.failure.into_inner();
                ControlFlow::Break(())
            });
            Err::<(), _>(failure.expect("decision replay failure"))
        });
        let Err(precision_wire_model::TypedFailureBoundaryError::Operation(mut error)) = outcome
        else {
            panic!("the decision replay must retain its original failure")
        };
        assert!(matches!(&error, ClaimDecisionSourceError::Projected { .. }));
        assert_eq!(
            error.classify(),
            precision_wire_model::SourceFailureClass::Unknown
        );
        let ClaimDecisionSourceError::Projected { source, .. } = &error else {
            panic!("a projected failure")
        };
        assert!(
            std::error::Error::source(source)
                .unwrap()
                .downcast_ref::<precision_wire_model::ModelProjectionError<
                    precision_binary_model::InputIdentitySourceError,
                >>()
                .is_some()
        );
        assert!(matches!(
            error.visit_diagnostics(&mut |_| panic!("raw fixture has no managed custody")),
            Ok(ControlFlow::Continue(()))
        ));
        assert_eq!(ledger.retained(), 1);
        drop(sibling);
        assert_eq!(ledger.retained(), 0);
    }
}

#[test]
fn validator_state_is_admitted_before_member_access_and_released_on_refusal() {
    let ledger = ScratchLedger::default();
    let context = SourceContext::charged(&ledger);
    let sibling = context.reserve(32, 1).unwrap();
    let mut calls = 0;
    assert_eq!(
        source_object_root(&EmptySourceObject, &mut |node| {
            calls += 1;
            let SourceNode::Object(object) = node else {
                panic!("the fixture is an object")
            };
            let error = validate(&context, object).unwrap_err();
            assert!(matches!(
                error,
                ClaimDecisionSourceError::Missing { member: "conflict" }
            ));
            assert_eq!(ledger.retained(), 32);
            ControlFlow::Continue(())
        }),
        ControlFlow::Continue(())
    );
    assert_eq!(calls, 1);
    let bytes = std::mem::size_of::<Seen>()
        + std::mem::size_of::<CanonicalSequence<ClaimId>>()
        + std::mem::size_of::<usize>()
        + std::mem::size_of::<ScratchGrant<'_>>();
    assert!(
        ledger.reserved(bytes as u64),
        "decision validation state requires {bytes} bytes"
    );
    drop(sibling);
    assert_eq!(ledger.retained(), 0);
}

#[test]
fn prior_typed_stop_precedes_validation_admission_and_member_access() {
    let ledger = ScratchLedger::default();
    let context = SourceContext::charged(&ledger);
    let flow = source_object_root(&EmptySourceObject, &mut |node| {
        let SourceNode::Object(object) = node else {
            panic!("the fixture is an object")
        };
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            assert_eq!(validate(&context, object).unwrap(), ControlFlow::Break(()));
            assert_eq!(ledger.retained(), 0);
            Err::<(), _>(std::io::Error::other("original decision stop"))
        });
        let Err(precision_wire_model::TypedFailureBoundaryError::Operation(error)) = outcome else {
            panic!("original decision stop was not returned")
        };
        assert_eq!(error.to_string(), "original decision stop");
        ControlFlow::Continue(())
    });
    assert_eq!(flow, ControlFlow::Continue(()));
}
