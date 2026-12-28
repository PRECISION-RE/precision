//! A constructed declaration constructs each occurrence once, however deeply the declarations nest.

#![forbid(unsafe_code)]

use std::convert::Infallible;
use std::ops::ControlFlow;
use std::sync::atomic::{AtomicUsize, Ordering};

use precision_project_format::SourceDocument;
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{
    ModelOperation, ModelVisitor, Projection, SourceConstruction, SourceContext, SourceModel,
    SourceNode,
};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

static COUNTED_CONSTRUCTIONS: AtomicUsize = AtomicUsize::new(0);

/// A bounded leaf that counts the constructions of its own occurrences.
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
        operation: &ModelOperation<'_, '_, '_, Self::Error>,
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
        operation: &ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
    ) -> Result<ControlFlow<(), Self>, Self::Error> {
        COUNTED_CONSTRUCTIONS.fetch_add(1, Ordering::SeqCst);
        Ok(<u32 as SourceConstruction>::construct_direct(operation, source)?.map_continue(Counted))
    }
}

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = InnerView)]
#[wire_source(error = InnerError, constructed)]
struct Inner {
    leaf: Counted,
}

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = OuterView)]
#[wire_source(error = OuterError, constructed)]
struct Outer {
    inner: Inner,
}

thread_local! {
    static STOP_IGNORING_CONSTRUCTIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[derive(Debug, Serialize, Deserialize, WireModel)]
#[serde(transparent)]
#[wire(view = StopIgnoringLeafView)]
struct StopIgnoringLeaf(u32);

impl SourceModel for StopIgnoringLeaf {
    type Error = Infallible;

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        _visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        match *source {}
    }

    fn with_source(
        _: &ModelOperation<'_, '_, '_, Self::Error>,
        _: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        Ok(visitor(&Self(0)).into())
    }
}

impl SourceConstruction for StopIgnoringLeaf {
    type Value = Self;

    fn construct_direct(
        _: &ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
    ) -> Result<ControlFlow<(), Self>, Self::Error> {
        STOP_IGNORING_CONSTRUCTIONS.with(|calls| calls.set(calls.get() + 1));
        if let SourceNode::NumberView(number) = source {
            let _ = number.visit_bytes(&mut |_| ControlFlow::Continue(()));
        }
        Ok(ControlFlow::Continue(Self(0)))
    }
}

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[serde(transparent)]
#[wire(view = StopGuardedView)]
#[wire_source(error = StopGuardedError, constructed)]
struct StopGuarded(StopIgnoringLeaf);

#[test]
fn constructed_newtype_stops_before_its_child_constructor() {
    STOP_IGNORING_CONSTRUCTIONS.with(|calls| calls.set(0));
    let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
        assert_eq!(capture.capture(), Ok(true));
        assert!(matches!(
            StopGuarded::construct_direct(
                &ModelOperation::raw(&SourceContext::refusing()),
                SourceNode::Null
            ),
            Ok(ControlFlow::Break(()))
        ));
        assert_eq!(STOP_IGNORING_CONSTRUCTIONS.with(std::cell::Cell::get), 0);
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(matches!(
        outcome,
        Err(precision_wire_model::TypedFailureBoundaryError::Operation(source))
            if source.kind() == std::io::ErrorKind::Interrupted
    ));
}

#[test]
fn constructed_newtype_keeps_a_stop_claimed_during_child_construction() {
    #[derive(Debug)]
    struct StoppingNumber<'a>(&'a precision_wire_model::TypedFailureCapture);
    impl precision_wire_model::SourceNumber for StoppingNumber<'_> {
        fn offset(&self) -> usize {
            0
        }

        fn visit_bytes(&self, visitor: &mut dyn FnMut(u8) -> ControlFlow<()>) -> ControlFlow<()> {
            assert_eq!(self.0.capture(), Ok(true));
            let _ = visitor(b'1');
            ControlFlow::Continue(())
        }
    }
    let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
        let number = StoppingNumber(capture);
        assert!(matches!(
            StopGuarded::construct_direct(
                &ModelOperation::raw(&SourceContext::refusing()),
                SourceNode::NumberView(&number),
            ),
            Ok(ControlFlow::Break(()))
        ));
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(matches!(
        outcome,
        Err(precision_wire_model::TypedFailureBoundaryError::Operation(source))
            if source.kind() == std::io::ErrorKind::Interrupted
    ));
}

#[test]
fn a_nested_constructed_declaration_constructs_each_occurrence_once() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(br#"{"inner":{"leaf":7}}"#, &memory).unwrap();
    COUNTED_CONSTRUCTIONS.store(0, Ordering::SeqCst);
    let outcome = document.with_model::<Outer, Infallible>(&mut |_| Ok(ControlFlow::Continue(())));
    assert!(
        outcome.is_ok(),
        "the nested document is accepted, got {outcome:?}"
    );
    assert_eq!(
        COUNTED_CONSTRUCTIONS.load(Ordering::SeqCst),
        1,
        "one occurrence is constructed once, not once per enclosing level"
    );

    let document = SourceDocument::parse(br#"[{"inner":{"leaf":7}}]"#, &memory).unwrap();
    COUNTED_CONSTRUCTIONS.store(0, Ordering::SeqCst);
    let mut delivered = 0;
    let outcome = document.with_model::<Vec<Outer>, Infallible>(&mut |value| {
        assert_eq!(COUNTED_CONSTRUCTIONS.load(Ordering::SeqCst), 1);
        let projected = precision_wire_model::project(value, &mut |root| {
            let precision_wire_model::WireNode::Sequence(sequence) = root else {
                panic!("expected the validated sequence")
            };
            sequence.visit_elements(&mut |_| {
                delivered += 1;
                ControlFlow::Continue(())
            })
        })
        .unwrap();
        Ok(projected.into())
    });
    assert!(matches!(outcome, Ok(Projection::Completed)));
    assert_eq!(delivered, 1);
    assert_eq!(COUNTED_CONSTRUCTIONS.load(Ordering::SeqCst), 2);
}
