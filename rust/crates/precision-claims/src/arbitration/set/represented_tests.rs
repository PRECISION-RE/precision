use std::cell::Cell;
use std::ops::ControlFlow;

use precision_wire_model::{
    NodeVisitor, Projection, WireNode, WireObject, WireText, WireValue, project,
};

use super::set_member_projection::SetMemberProjection;
use super::set_value_projection::SetValueProjection;

#[derive(Debug)]
struct Child<'a>(&'a Cell<usize>);

impl WireValue for Child<'_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        self.0.set(self.0.get() + 1);
        visitor(WireNode::Boolean(true))
    }
}

#[test]
fn set_member_and_value_names_do_not_project_children() {
    let first = Cell::new(0);
    let second = Cell::new(0);
    let left = Child(&first);
    let right = Child(&second);
    let member = SetMemberProjection {
        member: &left,
        membership: &right,
    };
    let value = SetValueProjection {
        entries: &left,
        closed_by: &right,
    };
    for object in [&member as &dyn WireObject, &value as &dyn WireObject] {
        assert_eq!(
            object.visit_represented_members(&mut |_, _| ControlFlow::Continue(())),
            ControlFlow::Continue(())
        );
    }
    assert_eq!((first.get(), second.get()), (0, 0));
    assert_eq!(
        value.visit_represented_members(&mut |name, provider| {
            if matches!(name, WireText::Utf8("closed_by")) {
                assert!(matches!(
                    project(provider, &mut |_| ControlFlow::Continue(())),
                    Ok(Projection::Completed)
                ));
            }
            ControlFlow::Continue(())
        }),
        ControlFlow::Continue(())
    );
    assert_eq!((first.get(), second.get()), (0, 1));
}
