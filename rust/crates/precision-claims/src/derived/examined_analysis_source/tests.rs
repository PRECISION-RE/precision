use std::{cell::Cell, ops::ControlFlow};

use precision_journal_model::AnalysisRevision;
use precision_wire_model::{
    ReleaseToken, ScratchAccount, ScratchGrant, ScratchRefusal, SourceContext, SourceNode,
    TypedFailureCapture, source_object_root,
};

use super::{ExaminedAnalysisMemberError, ExaminedAnalysisSourceError, validate};
use crate::test_support::{EmptySourceObject, ScratchLedger};

#[test]
fn analysis_inspection_distinguishes_missing_member_from_protocol_failure() {
    use precision_wire_model::{
        CollectionSourceError, ProjectionError, SourceFailureClass, SourceModel,
    };

    let missing = ExaminedAnalysisSourceError::Missing { member: "revision" };
    let protocol = ExaminedAnalysisSourceError::Members(CollectionSourceError::Producer(
        ProjectionError::ZeroRoot,
    ));
    assert_eq!(
        crate::ExaminedAnalysis::classify_source_failure(&missing),
        SourceFailureClass::SemanticRejection
    );
    assert_eq!(
        crate::ExaminedAnalysis::classify_source_failure(&protocol),
        SourceFailureClass::Operational
    );
}

#[derive(Debug)]
struct InvalidNamespace;

#[derive(Debug)]
struct ReleaseStoppingAccount<'capture> {
    capture: &'capture TypedFailureCapture,
    attempted: &'capture Cell<bool>,
    release_bytes: u64,
    claimed: Cell<bool>,
}

impl ScratchAccount for ReleaseStoppingAccount<'_> {
    fn reserve(
        &self,
        _: u64,
        _: u64,
    ) -> Result<precision_wire_model::SourceScratchReceipt, ScratchRefusal> {
        Ok(precision_wire_model::SourceScratchReceipt::raw())
    }
    fn reserve_scoped(
        &self,
        count: u64,
        bytes: u64,
    ) -> Result<precision_wire_model::ScopedSourceScratchReceipt<'_>, ScratchRefusal> {
        // Only this outer grant runs the late stop. A nested frame can have the same size.
        if count == 1 && bytes == self.release_bytes && !self.claimed.replace(true) {
            Ok(precision_wire_model::ScopedSourceScratchReceipt::borrowed_debit(self, bytes))
        } else {
            self.reserve(count, bytes).map(Into::into)
        }
    }
    fn release(&self, _: ReleaseToken, _: u64, _: u64) {}
    fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
        Ok(())
    }
}

impl precision_wire_model::SourceScratchLedger for ReleaseStoppingAccount<'_> {
    fn retire_source_debit(&self, bytes: u64) {
        assert_eq!(bytes, self.release_bytes);
        assert!(!self.attempted.replace(true));
        assert_eq!(self.capture.capture(), Ok(false));
    }
}

impl precision_wire_model::SourceProvider for InvalidNamespace {
    fn visit_source_position(
        &self,
        position: precision_wire_model::SourcePosition,
        visitor: &mut precision_wire_model::SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        if position.value() == 0 {
            precision_wire_model::source_sequence_root(self, visitor)
        } else {
            visitor(SourceNode::Null)
        }
    }
}

impl precision_wire_model::SourceObjectProvider for InvalidNamespace {
    fn visit_member_positions(
        &self,
        visitor: &mut dyn FnMut(
            precision_wire_model::WireText<'_>,
            precision_wire_model::SourcePosition,
        ) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        visitor(
            precision_wire_model::WireText::Utf8("namespaces"),
            precision_wire_model::SourcePosition::new(0),
        )
    }
}

impl precision_wire_model::SourceSequenceProvider for InvalidNamespace {
    fn visit_element_positions(
        &self,
        visitor: &mut dyn FnMut(precision_wire_model::SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        visitor(precision_wire_model::SourcePosition::new(1))
    }
}

#[test]
fn nested_namespace_replay_preserves_the_indexed_error() {
    let ledger = ScratchLedger::default();
    let context = SourceContext::charged(&ledger);
    let sibling = context.reserve(1, 1).unwrap();
    let identity = precision_binary_model::InputIdentity::of_content(b"incarnation");
    let revision = AnalysisRevision {
        canonical: precision_journal_model::Sequence::NONE,
        incarnation: identity,
        derived: precision_journal_model::Sequence::NONE,
        view: identity,
    };
    let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
        let mut failure = None;
        let _ = source_object_root(&InvalidNamespace, &mut |node| {
            let SourceNode::Object(object) = node else {
                panic!("examined object")
            };
            let view = super::ExaminedAnalysisSource {
                context,
                object,
                revision,
                capture,
                failure: std::cell::RefCell::default(),
            };
            let projection = precision_wire_model::project(&view, &mut |root| {
                let precision_wire_model::WireNode::Object(object) = root else {
                    panic!("examined view")
                };
                object.visit_members(&mut |_, member| match member {
                    precision_wire_model::WireNode::Sequence(namespaces) => namespaces
                        .visit_elements(&mut |_| panic!("invalid namespace was delivered")),
                    _ => ControlFlow::Continue(()),
                })
            });
            assert!(matches!(
                projection,
                Ok(precision_wire_model::Projection::Stopped)
            ));
            failure = view.failure.into_inner();
            ControlFlow::Break(())
        });
        Err::<(), _>(failure.expect("namespace replay failure"))
    });
    assert!(matches!(
        outcome,
        Err(precision_wire_model::TypedFailureBoundaryError::Operation(
            ExaminedAnalysisSourceError::Namespaces(
                precision_wire_model::CollectionSourceError::Element { index: 0, .. }
            )
        ))
    ));
    assert_eq!(ledger.retained(), 1);
    drop(sibling);
    assert_eq!(ledger.retained(), 0);
}

#[test]
fn prior_typed_stop_precedes_examined_shape_and_workspace() {
    use precision_wire_model::{SourceConstruction, SourceModel};

    let ledger = ScratchLedger::default();
    let context = SourceContext::charged(&ledger);
    let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
        assert_eq!(capture.capture(), Ok(true));
        assert!(matches!(
            crate::ExaminedAnalysis::construct_direct(
                &precision_wire_model::ModelOperation::raw(&context),
                SourceNode::Null
            ),
            Ok(ControlFlow::Break(()))
        ));
        assert!(matches!(
            crate::ExaminedAnalysis::with_source(
                &precision_wire_model::ModelOperation::raw(&context),
                SourceNode::Null,
                &mut |_| panic!("stopped visitor")
            ),
            Ok(precision_wire_model::Projection::Stopped)
        ));
        assert_eq!(ledger.retained(), 0);
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(
        matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
    );
}

#[test]
fn typed_stop_during_validation_admission_precedes_members() {
    use precision_wire_model::{ReleaseToken, ScratchAccount, TypedFailureCapture};
    use std::cell::Cell;

    #[derive(Debug)]
    struct StoppingAccount<'capture> {
        capture: &'capture TypedFailureCapture,
        attempts: Cell<usize>,
        releases: Cell<usize>,
        stop_on: usize,
        refuse: bool,
    }

    impl ScratchAccount for StoppingAccount<'_> {
        fn reserve(
            &self,
            _: u64,
            _: u64,
        ) -> Result<precision_wire_model::SourceScratchReceipt, ScratchRefusal> {
            let attempts = self.attempts.get() + 1;
            self.attempts.set(attempts);
            if attempts != self.stop_on {
                return Ok(precision_wire_model::SourceScratchReceipt::raw());
            }
            assert_eq!(self.capture.capture(), Ok(true));
            if self.refuse {
                Err(ScratchRefusal)
            } else {
                Ok(precision_wire_model::SourceScratchReceipt::raw())
            }
        }

        fn release(&self, _: ReleaseToken, _: u64, _: u64) {
            self.releases.set(self.releases.get() + 1);
        }

        fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
            panic!("stopped validation admits no entries")
        }
    }

    #[derive(Debug, Default)]
    struct CountingObject(Cell<usize>);

    impl precision_wire_model::SourceProvider for CountingObject {
        fn visit_source_position(
            &self,
            _: precision_wire_model::SourcePosition,
            _: &mut precision_wire_model::SourceVisitor<'_>,
        ) -> ControlFlow<()> {
            panic!("stopped validation visits no child")
        }
    }

    impl precision_wire_model::SourceObjectProvider for CountingObject {
        fn visit_member_positions(
            &self,
            _: &mut dyn FnMut(
                precision_wire_model::WireText<'_>,
                precision_wire_model::SourcePosition,
            ) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            self.0.set(self.0.get() + 1);
            ControlFlow::Continue(())
        }
    }

    for (stop_on, refuse) in [(1, false), (1, true), (2, false), (2, true)] {
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            let account = StoppingAccount {
                capture,
                attempts: Cell::new(0),
                releases: Cell::new(0),
                stop_on,
                refuse,
            };
            let context = SourceContext::charged(&account);
            let object = CountingObject::default();
            let flow = source_object_root(&object, &mut |node| {
                let SourceNode::Object(object) = node else {
                    panic!("the fixture is an object")
                };
                assert!(matches!(
                    validate(&context, object, None),
                    Ok(ControlFlow::Break(()))
                ));
                ControlFlow::Continue(())
            });
            assert!(flow.is_continue());
            assert_eq!(account.attempts.get(), stop_on);
            assert_eq!(account.releases.get(), stop_on - usize::from(refuse));
            assert_eq!(object.0.get(), 0);
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }
}

#[test]
fn revision_error_precedes_a_later_release_stop() {
    let attempted = Cell::new(false);
    let result = precision_wire_model::with_typed_failure_scope(|capture| {
        let account = ReleaseStoppingAccount {
            capture,
            attempted: &attempted,
            claimed: Cell::new(false),
            release_bytes: super::REVISION_STATE_BYTES,
        };
        let context = SourceContext::charged(&account);
        let mut failure = None;
        let _ = source_object_root(&EmptySourceObject, &mut |node| {
            let SourceNode::Object(object) = node else {
                panic!("the fixture is an object")
            };
            failure = Some(validate(&context, object, None));
            ControlFlow::Continue(())
        });
        failure.expect("object callback reached")
    });
    assert!(attempted.get());
    assert!(matches!(
        result,
        Err(precision_wire_model::TypedFailureBoundaryError::Operation(
            ExaminedAnalysisSourceError::Missing { member: "revision" }
        ))
    ));
}

#[test]
fn namespace_error_precedes_a_later_release_stop() {
    let attempted = Cell::new(false);
    let result = precision_wire_model::with_typed_failure_scope(|capture| {
        let account = ReleaseStoppingAccount {
            capture,
            attempted: &attempted,
            claimed: Cell::new(false),
            release_bytes: super::NAMESPACE_STATE_BYTES,
        };
        let context = SourceContext::charged(&account);
        let identity = precision_binary_model::InputIdentity::of_content(b"incarnation");
        let revision = AnalysisRevision {
            canonical: precision_journal_model::Sequence::NONE,
            incarnation: identity,
            derived: precision_journal_model::Sequence::NONE,
            view: identity,
        };
        let mut failure = None;
        let _ = source_object_root(&InvalidNamespace, &mut |node| {
            let SourceNode::Object(object) = node else {
                panic!("the fixture is an object")
            };
            let grant = context.reserve(1, super::NAMESPACE_STATE_BYTES).unwrap();
            let nested = context.reserve(1, super::NAMESPACE_STATE_BYTES).unwrap();
            drop(nested);
            assert!(!attempted.get());
            failure = Some(precision_wire_model::with_typed_failure_state(
                (&context, object, revision, None, grant),
                super::guarded_namespaces,
            ));
            ControlFlow::Continue(())
        });
        match failure.expect("object callback reached") {
            Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) => {
                Err::<(), _>(source)
            }
            other => panic!("namespace failure: {other:?}"),
        }
    });
    assert!(attempted.get());
    assert!(matches!(
        result,
        Err(precision_wire_model::TypedFailureBoundaryError::Operation(
            ExaminedAnalysisSourceError::Members(_)
        ))
    ));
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
            let error = validate(&context, object, None).unwrap_err();
            assert!(matches!(
                error,
                ExaminedAnalysisSourceError::Missing { member: "revision" }
            ));
            assert_eq!(ledger.retained(), 32);
            ControlFlow::Continue(())
        }),
        ControlFlow::Continue(())
    );
    assert_eq!(calls, 1);
    let bytes = std::mem::size_of::<Option<AnalysisRevision>>()
        + std::mem::size_of::<bool>()
        + std::mem::size_of::<
            Result<
                precision_wire_model::Projection,
                precision_wire_model::CollectionSourceError<ExaminedAnalysisMemberError>,
            >,
        >()
        + std::mem::size_of::<Result<ControlFlow<(), AnalysisRevision>, ExaminedAnalysisSourceError>>(
        )
        + std::mem::size_of::<Result<ScratchGrant<'_>, ScratchRefusal>>()
        + std::mem::size_of::<ScratchGrant<'_>>();
    assert!(
        ledger.reserved(bytes as u64),
        "examined validation state requires {bytes} bytes"
    );
    drop(sibling);
    assert_eq!(ledger.retained(), 0);
}
