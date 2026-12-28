use std::cell::Cell;
use std::ops::ControlFlow;

use precision_wire_model::{
    NodeVisitor, Projection, WireNode, WireObject, WireText, WireValue, project,
};
use precision_wire_model_derive::WireModel;
use serde::Serialize;

#[derive(Debug, Serialize)]
struct Counted<'a> {
    #[serde(skip)]
    visits: &'a Cell<usize>,
}

#[derive(Debug, Serialize)]
struct MissingRoot;

impl WireValue for MissingRoot {
    fn visit_root(&self, _: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }
}

#[derive(Debug, Serialize, WireModel)]
#[wire(view = BrokenView)]
#[expect(
    clippy::struct_field_names,
    reason = "the assertions look for the member of this name"
)]
struct Broken<'a> {
    first: Counted<'a>,
    broken: MissingRoot,
    last: Counted<'a>,
}

impl WireValue for Counted<'_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        self.visits.set(self.visits.get() + 1);
        visitor(WireNode::Text(WireText::Utf8("value")))
    }
}

#[derive(Debug, Serialize, WireModel)]
#[wire(view = OwnedView)]
struct Owned<'a> {
    first: Counted<'a>,
    second: Counted<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    absent: Option<String>,
}

#[derive(Debug, Serialize, WireModel)]
#[serde(tag = "kind", content = "payload")]
#[wire(view = AdjacentView)]
enum Adjacent<'a> {
    Value { child: Counted<'a> },
}

#[derive(Debug, Serialize, WireModel)]
#[serde(tag = "kind")]
#[wire(view = InternalView)]
enum Internal<'a> {
    Value {
        child: Counted<'a>,
        #[serde(with = "precision_decimal_integer::decimal_string")]
        count: u64,
    },
}

#[derive(Debug, Serialize, WireModel)]
#[serde(tag = "kind", content = "payload")]
#[wire(view = GenericAdjacentView)]
enum GenericAdjacent<'a, T: ?Sized, const N: usize> {
    Value {
        value: &'a str,
        #[serde(skip)]
        ignored: &'a T,
        #[serde(skip)]
        marker: [(); N],
    },
}

#[test]
fn owned_names_do_not_project_unselected_children() {
    let first = Cell::new(0);
    let second = Cell::new(0);
    let value = Owned {
        first: Counted { visits: &first },
        second: Counted { visits: &second },
        absent: None,
    };
    let mut names = Vec::new();
    assert_eq!(
        value.visit_represented_members(&mut |name, _| {
            let WireText::Utf8(name) = name else {
                panic!("expected UTF-8 name")
            };
            names.push(name.to_owned());
            ControlFlow::Continue(())
        }),
        ControlFlow::Continue(())
    );
    assert_eq!(names, ["first", "second"]);
    assert_eq!((first.get(), second.get()), (0, 0));
    assert_eq!(
        value.visit_represented_members(&mut |name, provider| {
            if matches!(name, WireText::Utf8("second")) {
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

#[test]
fn adjacent_payload_projects_only_when_selected() {
    let visits = Cell::new(0);
    let value = Adjacent::Value {
        child: Counted { visits: &visits },
    };
    assert_eq!(
        value.visit_represented_members(&mut |_, _| ControlFlow::Continue(())),
        ControlFlow::Continue(())
    );
    assert_eq!(visits.get(), 0);
    assert_eq!(
        value.visit_represented_members(&mut |name, provider| {
            if matches!(name, WireText::Utf8("payload")) {
                assert!(matches!(
                    project(provider, &mut |node| {
                        let WireNode::Object(payload) = node else {
                            panic!("expected payload object")
                        };
                        payload.visit_represented_members(&mut |_, child| {
                            assert!(matches!(
                                project(child, &mut |_| ControlFlow::Continue(())),
                                Ok(Projection::Completed)
                            ));
                            ControlFlow::Continue(())
                        })
                    }),
                    Ok(Projection::Completed)
                ));
            }
            ControlFlow::Continue(())
        }),
        ControlFlow::Continue(())
    );
    assert_eq!(visits.get(), 1);
}

#[test]
fn internal_tag_and_decimal_leave_unselected_child_unprojected() {
    let visits = Cell::new(0);
    let value = Internal::Value {
        child: Counted { visits: &visits },
        count: 17,
    };
    let mut names = Vec::new();
    assert_eq!(
        value.visit_represented_members(&mut |name, provider| {
            let WireText::Utf8(name) = name else {
                panic!("expected UTF-8 name")
            };
            names.push(name.to_owned());
            if name == "count" {
                assert!(matches!(
                    project(provider, &mut |node| {
                        assert!(matches!(node, WireNode::Text(_)));
                        ControlFlow::Continue(())
                    }),
                    Ok(Projection::Completed)
                ));
            }
            ControlFlow::Continue(())
        }),
        ControlFlow::Continue(())
    );
    assert_eq!(names, ["kind", "child", "count"]);
    assert_eq!(visits.get(), 0);
}

#[test]
fn selected_later_child_preserves_its_root_failure() {
    let visits = Cell::new(0);
    let value = Broken {
        first: Counted { visits: &visits },
        broken: MissingRoot,
        last: Counted { visits: &visits },
    };
    let mut names = Vec::new();
    let outcome = project(&value, &mut |node| {
        let WireNode::Object(object) = node else {
            panic!("expected object")
        };
        object.visit_represented_members(&mut |name, provider| {
            let WireText::Utf8(name) = name else {
                panic!("expected UTF-8 name")
            };
            names.push(name.to_owned());
            if name == "broken" {
                precision_wire_model::visit_child(provider, &mut |_| ControlFlow::Continue(()))
            } else {
                ControlFlow::Continue(())
            }
        })
    });
    assert!(outcome.is_err());
    assert_eq!(names, ["first", "broken"]);
    assert_eq!(visits.get(), 0);
}

#[test]
fn adjacent_payload_retains_borrowed_unsized_and_const_parameters() {
    let value = GenericAdjacent::<str, 2>::Value {
        value: "kept",
        ignored: "ignored",
        marker: [(); 2],
    };
    let GenericAdjacent::Value {
        ignored, marker, ..
    } = &value;
    assert_eq!(*ignored, "ignored");
    assert_eq!(marker.len(), 2);
    assert_eq!(
        value.visit_represented_members(&mut |name, provider| {
            if matches!(name, WireText::Utf8("payload")) {
                assert!(matches!(
                    project(provider, &mut |node| {
                        let WireNode::Object(payload) = node else {
                            panic!("expected payload object")
                        };
                        let mut names = Vec::new();
                        let outcome = payload.visit_represented_members(&mut |name, _| {
                            let WireText::Utf8(name) = name else {
                                panic!("expected UTF-8 name")
                            };
                            names.push(name.to_owned());
                            ControlFlow::Continue(())
                        });
                        assert_eq!(names, ["value"]);
                        outcome
                    }),
                    Ok(Projection::Completed)
                ));
            }
            ControlFlow::Continue(())
        }),
        ControlFlow::Continue(())
    );
}
