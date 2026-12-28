use std::{cell::Cell, ops::ControlFlow};

use precision_wire_model::{
    SourceContext, SourceNode, SourceObjectProvider, SourcePosition, SourceProvider,
    SourceSequenceProvider, SourceVisitor, TypedFailureCapture, WireSequence, WireText,
};

use super::SelectedAnalysisSetSource;
use crate::test_support::ScratchLedger;

#[test]
fn diagnostic_traversal_preserves_the_selected_analysis_occurrence() {
    use super::{SelectedAnalysisSetItemError, SelectedAnalysisSetSourceError};
    use precision_wire_model::{
        CollectionSourceError, ObjectModelError, SourceModel, SourceShape, SourceShapeError,
    };

    let mut source = SelectedAnalysisSetSourceError::Sequence(CollectionSourceError::Element {
        index: 2,
        source: SelectedAnalysisSetItemError::Element(ObjectModelError::Shape(
            SourceShapeError::Mismatch {
                expected: SourceShape::Object,
                found: SourceShape::Null,
            },
        )),
    });
    let mut visitor = |_| panic!("shape failure owns no diagnostic custody");
    assert!(
        super::SelectedAnalysisSet::visit_source_failure_diagnostics(&mut source, &mut visitor)
            .unwrap()
            .is_continue()
    );
    assert!(matches!(
        source,
        SelectedAnalysisSetSourceError::Sequence(CollectionSourceError::Element {
            index: 2,
            source: SelectedAnalysisSetItemError::Element(ObjectModelError::Shape(_))
        })
    ));
}

#[derive(Debug)]
struct StoppedSelection<'scope> {
    capture: &'scope TypedFailureCapture,
}

impl SourceProvider for StoppedSelection<'_> {
    fn visit_source_position(
        &self,
        _: SourcePosition,
        visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        precision_wire_model::source_object_root(self, visitor)
    }
}

impl SourceObjectProvider for StoppedSelection<'_> {
    fn visit_member_positions(
        &self,
        _: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        assert_eq!(self.capture.capture(), Ok(true));
        ControlFlow::Break(())
    }
}

impl SourceSequenceProvider for StoppedSelection<'_> {
    fn visit_element_positions(
        &self,
        visitor: &mut dyn FnMut(SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        visitor(SourcePosition::new(0))
    }
}

#[test]
fn stopped_element_model_does_not_become_sequence_completion() {
    let ledger = ScratchLedger::default();
    let context = SourceContext::charged(&ledger);
    let visited = Cell::new(false);
    let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
        let provider = StoppedSelection { capture };
        let root = precision_wire_model::source_sequence_root(&provider, &mut |node| {
            let SourceNode::Sequence(sequence) = node else {
                panic!("sequence root")
            };
            let view = SelectedAnalysisSetSource {
                context,
                sequence,
                capture,
                failure: std::cell::RefCell::default(),
            };
            assert!(
                view.visit_elements(&mut |_| {
                    visited.set(true);
                    ControlFlow::Continue(())
                })
                .is_break()
            );
            ControlFlow::Break(())
        });
        assert!(root.is_break());
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(
        matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
    );
    assert!(!visited.get());
    assert_eq!(ledger.retained(), 0);
}

#[test]
fn selected_set_replay_retains_the_original_element_failure_through_root_completion() {
    #[derive(Debug)]
    struct InvalidSelection;
    impl SourceProvider for InvalidSelection {
        fn visit_source_position(
            &self,
            _: SourcePosition,
            visitor: &mut SourceVisitor<'_>,
        ) -> ControlFlow<()> {
            visitor(SourceNode::Null)
        }
    }
    impl SourceSequenceProvider for InvalidSelection {
        fn visit_element_positions(
            &self,
            visitor: &mut dyn FnMut(SourcePosition) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            visitor(SourcePosition::new(0))
        }
    }
    let ledger = ScratchLedger::default();
    let context = SourceContext::charged(&ledger);
    let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
        let mut retained_failure = None;
        let _ = precision_wire_model::source_sequence_root(&InvalidSelection, &mut |node| {
            let SourceNode::Sequence(sequence) = node else {
                panic!("sequence root")
            };
            let view = SelectedAnalysisSetSource {
                context,
                sequence,
                capture,
                failure: std::cell::RefCell::default(),
            };
            let projected = precision_wire_model::project(&view, &mut |node| {
                let precision_wire_model::WireNode::Sequence(elements) = node else {
                    panic!("wire sequence")
                };
                elements.visit_elements(&mut |_| panic!("invalid element delivered"))
            });
            assert!(matches!(
                projected,
                Ok(precision_wire_model::Projection::Stopped)
            ));
            let failure = view.failure.into_inner().expect("original element failure");
            assert!(matches!(
                &failure,
                super::SelectedAnalysisSetSourceError::Sequence(_)
            ));
            retained_failure = Some(failure);
            ControlFlow::Break(())
        });
        Err::<(), _>(retained_failure.expect("retained element failure"))
    });
    assert!(matches!(
        outcome,
        Err(precision_wire_model::TypedFailureBoundaryError::Operation(
            super::SelectedAnalysisSetSourceError::Sequence(_)
        ))
    ));
    assert_eq!(ledger.retained(), 0);
}

#[test]
fn selected_set_admission_stop_precedes_refusal_and_sequence_visitation() {
    use precision_wire_model::{ScratchAccount, ScratchRefusal, SourceModel};

    #[derive(Debug)]
    struct EmptySelection<'a> {
        visited: &'a Cell<bool>,
    }
    impl SourceProvider for EmptySelection<'_> {
        fn visit_source_position(
            &self,
            _: SourcePosition,
            _: &mut SourceVisitor<'_>,
        ) -> ControlFlow<()> {
            panic!("empty sequence has no position")
        }
    }
    impl SourceSequenceProvider for EmptySelection<'_> {
        fn visit_element_positions(
            &self,
            _: &mut dyn FnMut(SourcePosition) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            self.visited.set(true);
            ControlFlow::Continue(())
        }
    }
    #[derive(Debug)]
    struct StoppingAccount<'a> {
        capture: &'a TypedFailureCapture,
        refuse: bool,
    }
    impl ScratchAccount for StoppingAccount<'_> {
        fn reserve(
            &self,
            _: u64,
            _: u64,
        ) -> Result<precision_wire_model::SourceScratchReceipt, ScratchRefusal> {
            assert_eq!(self.capture.capture(), Ok(true));
            if self.refuse {
                Err(ScratchRefusal)
            } else {
                Ok(precision_wire_model::SourceScratchReceipt::raw())
            }
        }
        fn release(&self, _: precision_wire_model::ReleaseToken, _: u64, _: u64) {}
        fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
            Ok(())
        }
    }
    for refuse in [false, true] {
        let visited = Cell::new(false);
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            let account = StoppingAccount { capture, refuse };
            let context = SourceContext::charged(&account);
            let _ = precision_wire_model::source_sequence_root(
                &EmptySelection { visited: &visited },
                &mut |source| {
                    assert!(matches!(
                        crate::SelectedAnalysisSet::with_source(
                            &precision_wire_model::ModelOperation::raw(&context),
                            source,
                            &mut |_| panic!("stopped selection visitor")
                        ),
                        Ok(precision_wire_model::Projection::Stopped)
                    ));
                    ControlFlow::Break(())
                },
            );
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
        assert!(!visited.get());
    }
}
