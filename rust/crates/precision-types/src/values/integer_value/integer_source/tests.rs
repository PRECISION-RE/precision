use std::{cell::Cell, ops::ControlFlow};

use precision_wire_model::{
    CollectionSourceError, ModelOperation, ReleaseToken, ScalarSourceError, ScratchAccount,
    ScratchRefusal, SourceContext, SourceNode, SourcePosition, SourceProvider,
    SourceSequenceProvider, SourceShape, SourceShapeError, SourceVisitor, WireNode, WireText,
};

use super::{IntegerSourceError, IntegerValue, SourceConstruction, SourceModel};

mod owned;

#[test]
fn integer_inspection_distinguishes_shape_and_protocol() {
    use precision_wire_model::{ProjectionError, SourceFailureClass};

    let shape = IntegerSourceError::Shape(SourceShapeError::Mismatch {
        expected: SourceShape::Sequence,
        found: SourceShape::Null,
    });
    let protocol =
        IntegerSourceError::Sequence(CollectionSourceError::Producer(ProjectionError::ZeroRoot));
    assert_eq!(
        IntegerValue::classify_source_failure(&shape),
        SourceFailureClass::SemanticRejection
    );
    assert_eq!(
        IntegerValue::classify_source_failure(&protocol),
        SourceFailureClass::Operational
    );
}

#[derive(Debug, Default)]
struct Account(Cell<u64>);

impl ScratchAccount for Account {
    fn reserve(
        &self,
        count: u64,
        element_size: u64,
    ) -> Result<precision_wire_model::SourceScratchReceipt, ScratchRefusal> {
        let bytes = count.checked_mul(element_size).ok_or(ScratchRefusal)?;
        self.0
            .set(self.0.get().checked_add(bytes).ok_or(ScratchRefusal)?);
        Ok(precision_wire_model::SourceScratchReceipt::raw())
    }

    fn release(&self, _: ReleaseToken, count: u64, element_size: u64) {
        self.0.set(self.0.get() - count * element_size);
    }

    fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
        Ok(())
    }
}

#[derive(Debug, Default)]
struct ChangingByte(Cell<usize>);

impl SourceProvider for ChangingByte {
    fn visit_source_position(
        &self,
        _: SourcePosition,
        visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        let visits = self.0.get();
        self.0.set(visits + 1);
        if visits == 0 {
            visitor(SourceNode::Number("1"))
        } else {
            visitor(SourceNode::Text(WireText::Utf8("invalid")))
        }
    }
}

impl SourceSequenceProvider for ChangingByte {
    fn visit_element_positions(
        &self,
        visitor: &mut dyn FnMut(SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        visitor(SourcePosition::new(0))
    }
}

#[test]
fn replay_failure_preserves_the_original_indexed_byte_cause() {
    let account = Account::default();
    let context = SourceContext::charged(&account);
    let sibling = context.reserve(1, 1).unwrap();
    let provider = ChangingByte::default();
    let mut outcome = None;
    let _ = precision_wire_model::source_sequence_root(&provider, &mut |node| {
        outcome = Some(IntegerValue::with_source(
            &ModelOperation::raw(&context),
            node,
            &mut |value| {
                let projection = precision_wire_model::project(value, &mut |root| {
                    let WireNode::Sequence(sequence) = root else {
                        panic!("integer sequence")
                    };
                    sequence.visit_elements(&mut |_| panic!("invalid replay byte was delivered"))
                });
                assert!(matches!(
                    projection,
                    Ok(precision_wire_model::Projection::Stopped)
                ));
                ControlFlow::Break(())
            },
        ));
        ControlFlow::Continue(())
    });
    assert!(matches!(
        outcome.unwrap(),
        Err(IntegerSourceError::Sequence(
            CollectionSourceError::Element {
                index: 0,
                source: ScalarSourceError::Shape(SourceShapeError::Mismatch {
                    expected: SourceShape::Number,
                    found: SourceShape::Text,
                }),
            }
        ))
    ));
    assert_eq!(provider.0.get(), 2);
    assert_eq!(account.0.get(), 1);
    drop(sibling);
    assert_eq!(account.0.get(), 0);
}

#[test]
fn prior_typed_stop_precedes_integer_shape_and_workspace() {
    let account = Account::default();
    let context = SourceContext::charged(&account);
    let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
        assert_eq!(capture.capture(), Ok(true));
        assert!(matches!(
            IntegerValue::construct_direct(&ModelOperation::raw(&context), SourceNode::Null),
            Ok(ControlFlow::Break(()))
        ));
        assert!(matches!(
            IntegerValue::with_source(
                &ModelOperation::raw(&context),
                SourceNode::Null,
                &mut |_| panic!("stopped visitor")
            ),
            Ok(precision_wire_model::Projection::Stopped)
        ));
        assert_eq!(account.0.get(), 0);
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(
        matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
    );
}

#[test]
fn integer_view_unwind_releases_its_scope_and_keeps_sibling() {
    let account = Account::default();
    let context = SourceContext::charged(&account);
    let sibling = context.reserve(1, 1).unwrap();
    let provider = ChangingByte::default();
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = precision_wire_model::source_sequence_root(&provider, &mut |node| {
            let _ = IntegerValue::with_source(&ModelOperation::raw(&context), node, &mut |_| {
                panic!("view unwind")
            });
            ControlFlow::Continue(())
        });
    }));
    assert!(panic.is_err());
    assert_eq!(account.0.get(), 1);
    drop(sibling);
    assert_eq!(account.0.get(), 0);
}

#[test]
fn visitor_cannot_turn_an_earlier_typed_stop_into_completion() {
    let account = Account::default();
    let context = SourceContext::charged(&account);
    let sibling = context.reserve(1, 1).unwrap();
    let provider = ChangingByte::default();
    let outcome = precision_wire_model::with_typed_failure_scope(|earlier| {
        let mut projection = None;
        let _ = precision_wire_model::source_sequence_root(&provider, &mut |node| {
            projection = Some(IntegerValue::with_source(
                &ModelOperation::raw(&context),
                node,
                &mut |_| {
                    assert_eq!(earlier.capture(), Ok(true));
                    ControlFlow::Continue(())
                },
            ));
            ControlFlow::Break(())
        });
        assert!(matches!(
            projection,
            Some(Ok(precision_wire_model::Projection::Stopped))
        ));
        assert_eq!(account.0.get(), 1);
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(
        matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
    );
    drop(sibling);
    assert_eq!(account.0.get(), 0);
}
