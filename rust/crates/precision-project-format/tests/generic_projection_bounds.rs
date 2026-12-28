//! Generic wire projections bound only the field types that participate.

use precision_wire_model::{Projection, project};
use precision_wire_model_derive::WireModel;
use serde::Serialize;
use std::{marker::PhantomData, ops::ControlFlow};

/// A type with no wire capability: it must never be required to project.
#[derive(Debug)]
struct NotWire;

#[derive(Debug, Serialize, WireModel)]
#[wire(view = SkippedParameterView)]
struct SkippedParameter<T> {
    value: u8,
    #[serde(skip)]
    ignored: T,
}

#[derive(Debug, Serialize, WireModel)]
#[wire(view = UnusedParameterView)]
struct UnusedParameter<T> {
    value: u8,
    #[serde(skip)]
    marker: PhantomData<T>,
}

#[derive(Debug, Serialize, WireModel)]
#[wire(view = ParticipatingParameterView)]
struct ParticipatingParameter<T> {
    value: T,
}

#[test]
fn skipped_and_unused_parameters_acquire_no_wire_bound() {
    let skipped = SkippedParameter {
        value: 7,
        ignored: NotWire,
    };
    assert_eq!(
        project(&skipped, &mut |_| ControlFlow::Continue(())).unwrap(),
        Projection::Completed
    );
    let _ = &skipped.ignored;
    let unused = UnusedParameter::<NotWire> {
        value: 7,
        marker: PhantomData,
    };
    assert_eq!(
        project(&unused, &mut |_| ControlFlow::Continue(())).unwrap(),
        Projection::Completed
    );
}

#[derive(Debug, Serialize, WireModel)]
#[wire(view = PayloadView)]
struct Payload {
    value: u8,
}

#[derive(Debug, Serialize, WireModel)]
#[serde(tag = "kind")]
#[wire(view = GenericInternalView)]
enum GenericInternal<T> {
    Child(T),
}

#[test]
fn generic_internal_newtype_projects_an_object_parameter() {
    let value = GenericInternal::Child(Payload { value: 7 });
    assert_eq!(
        project(&value, &mut |_| ControlFlow::Continue(())).unwrap(),
        Projection::Completed
    );
}

#[derive(Debug, Serialize, WireModel)]
#[wire(view = BorrowedLabelView)]
struct BorrowedLabel<'a> {
    label: &'a str,
}

#[derive(Debug, WireModel)]
#[wire(view = FixedWidthView)]
struct FixedWidth<const N: usize> {
    value: [u8; N],
}

#[test]
fn borrowed_lifetime_and_const_parameters_project() {
    let label = BorrowedLabel { label: "label" };
    assert_eq!(
        project(&label, &mut |_| ControlFlow::Continue(())).unwrap(),
        Projection::Completed
    );
    let fixed = FixedWidth::<2> { value: [1, 2] };
    assert_eq!(
        project(&fixed, &mut |_| ControlFlow::Continue(())).unwrap(),
        Projection::Completed
    );
}

#[derive(Debug, Serialize, WireModel)]
#[serde(transparent)]
#[wire(view = TransparentPayloadView)]
struct TransparentPayload<T>(T);

#[test]
fn transparent_generic_newtype_forwards_its_object_capability() {
    fn require_object<T: precision_wire_model::WireObject>() {}
    require_object::<TransparentPayload<Payload>>();
    let value = TransparentPayload(Payload { value: 7 });
    let mut members = 0;
    let outcome = precision_wire_model::WireObject::visit_members(&value, &mut |_, _| {
        members += 1;
        ControlFlow::Continue(())
    });
    assert_eq!(outcome, ControlFlow::Continue(()));
    assert_eq!(members, 1);
}

#[derive(Debug, WireModel)]
#[wire(view = UnsizedHolderView)]
struct UnsizedHolder<'a, T: ?Sized> {
    value: &'a T,
}

#[test]
fn unsized_parameter_projects_through_its_reference() {
    let holder: UnsizedHolder<'_, str> = UnsizedHolder { value: "label" };
    assert_eq!(
        project(&holder, &mut |_| ControlFlow::Continue(())).unwrap(),
        Projection::Completed
    );
}

#[test]
fn heterogeneous_wire_values_dispatch_through_one_erased_collection() {
    let values: Vec<Box<dyn precision_wire_model::WireValue>> = vec![
        Box::new(SkippedParameter {
            value: 7,
            ignored: NotWire,
        }),
        Box::new(BorrowedLabel { label: "label" }),
        Box::new(FixedWidth::<2> { value: [1, 2] }),
    ];
    for value in &values {
        assert_eq!(
            project(value.as_ref(), &mut |_| ControlFlow::Continue(())).unwrap(),
            Projection::Completed
        );
    }
}

#[test]
fn participating_parameter_projects_through_its_wire_capability() {
    let participating = ParticipatingParameter { value: 7_u8 };
    assert_eq!(
        project(&participating, &mut |_| ControlFlow::Continue(())).unwrap(),
        Projection::Completed
    );
}
