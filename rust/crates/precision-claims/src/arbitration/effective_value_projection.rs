use precision_wire_model::{
    MemberVisitor, NodeVisitor, WireNode, WireObject, WireText, WireValue, visit_child,
};

/// Borrowed effective value shared by owned and scoped resolution.
#[derive(Debug)]
pub(super) enum EffectiveValueProjection<'a> {
    DataType(&'a dyn WireValue),
    Prototype(&'a dyn WireValue),
    CallingConvention {
        assertion: &'a dyn WireValue,
        common_storage: Option<&'a dyn WireValue>,
    },
    SwitchLayout(&'a dyn WireValue),
    SwitchTargets(&'a dyn WireValue),
    CrossReferences(&'a dyn WireValue),
    CallTargets(&'a dyn WireValue),
    FunctionBoundaries(&'a dyn WireValue),
    NoReturn(&'a dyn WireValue),
    Name {
        primary: &'a dyn WireValue,
        aliases: &'a dyn WireValue,
    },
    Comments(&'a dyn WireValue),
}

impl WireValue for EffectiveValueProjection<'_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> std::ops::ControlFlow<()> {
        visitor(WireNode::Object(self))
    }
}

impl WireObject for EffectiveValueProjection<'_> {
    fn visit_members(&self, visitor: &mut MemberVisitor<'_>) -> std::ops::ControlFlow<()> {
        visitor(
            WireText::Utf8("kind"),
            WireNode::Text(WireText::Utf8(self.kind())),
        )?;
        self.visit_payload(&mut |name, value| visit_child(value, &mut |node| visitor(name, node)))
    }
    fn visit_represented_members(
        &self,
        visitor: &mut precision_wire_model::RepresentedMemberVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        visitor(
            WireText::Utf8("kind"),
            &WireNode::Text(WireText::Utf8(self.kind())),
        )?;
        self.visit_payload(visitor)
    }
}

impl EffectiveValueProjection<'_> {
    fn kind(&self) -> &'static str {
        match self {
            Self::DataType(_) => "data_type",
            Self::Prototype(_) => "prototype",
            Self::CallingConvention { .. } => "calling_convention",
            Self::SwitchLayout(_) => "switch_layout",
            Self::SwitchTargets(_) => "switch_targets",
            Self::CrossReferences(_) => "cross_references",
            Self::CallTargets(_) => "call_targets",
            Self::FunctionBoundaries(_) => "function_boundaries",
            Self::NoReturn(_) => "no_return",
            Self::Name { .. } => "name",
            Self::Comments(_) => "comments",
        }
    }
    fn visit_payload(
        &self,
        visitor: &mut precision_wire_model::RepresentedMemberVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        let (field, value) = match self {
            Self::DataType(value) | Self::Prototype(value) => ("assertion", *value),
            Self::CallingConvention { assertion, .. } => ("assertion", *assertion),
            Self::SwitchLayout(value) => ("layout", *value),
            Self::SwitchTargets(value) | Self::CallTargets(value) => ("targets", *value),
            Self::CrossReferences(value) => ("references", *value),
            Self::FunctionBoundaries(value) => ("body", *value),
            Self::NoReturn(value) => ("behavior", *value),
            Self::Name { primary, .. } => ("primary", *primary),
            Self::Comments(value) => ("groups", *value),
        };
        visitor(WireText::Utf8(field), value)?;
        match self {
            Self::CallingConvention {
                common_storage: Some(common),
                ..
            } => {
                visitor(WireText::Utf8("common_storage"), *common)?;
            }
            Self::Name { aliases, .. } => {
                visitor(WireText::Utf8("aliases"), *aliases)?;
            }
            _ => {}
        }
        std::ops::ControlFlow::Continue(())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::ops::ControlFlow;

    use precision_wire_model::{
        NodeVisitor, Projection, WireNode, WireObject, WireText, WireValue, project,
    };

    use super::EffectiveValueProjection;

    #[derive(Debug)]
    struct Child<'a> {
        visits: &'a Cell<usize>,
        delivers: bool,
    }

    impl WireValue for Child<'_> {
        fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
            self.visits.set(self.visits.get() + 1);
            if self.delivers {
                visitor(WireNode::Boolean(true))
            } else {
                ControlFlow::Continue(())
            }
        }
    }

    #[test]
    fn represented_effective_members_project_only_the_selected_child() {
        let selected = Cell::new(0);
        let later = Cell::new(0);
        let assertion = Child {
            visits: &selected,
            delivers: true,
        };
        let failing = Child {
            visits: &later,
            delivers: false,
        };
        let value = EffectiveValueProjection::CallingConvention {
            assertion: &assertion,
            common_storage: Some(&failing),
        };
        assert_eq!(
            value.visit_members(&mut |name, node| {
                assert!(matches!(name, WireText::Utf8("kind")));
                assert!(matches!(node, WireNode::Text(_)));
                ControlFlow::Break(())
            }),
            ControlFlow::Break(())
        );
        assert_eq!((selected.get(), later.get()), (0, 0));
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
        assert_eq!(names, ["kind", "assertion", "common_storage"]);
        assert_eq!((selected.get(), later.get()), (0, 0));
        assert_eq!(
            value.visit_represented_members(&mut |name, provider| {
                if matches!(name, WireText::Utf8("assertion")) {
                    assert!(matches!(
                        project(provider, &mut |_| ControlFlow::Continue(())),
                        Ok(Projection::Completed)
                    ));
                }
                ControlFlow::Continue(())
            }),
            ControlFlow::Continue(())
        );
        assert_eq!((selected.get(), later.get()), (1, 0));
        assert_eq!(
            value.visit_represented_members(&mut |name, provider| {
                if matches!(name, WireText::Utf8("common_storage")) {
                    assert!(matches!(
                        project(provider, &mut |_| ControlFlow::Continue(())),
                        Err(precision_wire_model::ProjectionError::ZeroRoot)
                    ));
                    return ControlFlow::Break(());
                }
                ControlFlow::Continue(())
            }),
            ControlFlow::Break(())
        );
        assert_eq!((selected.get(), later.get()), (1, 1));
    }

    #[test]
    fn constraint_and_scalar_names_leave_children_unprojected() {
        use super::super::error::ConstraintViolationProjection;
        use super::super::primary_name_projection::PrimaryNameProjection;
        use super::super::scalar_value_projection::ScalarValueProjection;
        use super::super::value_support_projection::ValueSupportProjection;

        let visits = Cell::new(0);
        let child = Child {
            visits: &visits,
            delivers: true,
        };
        let claims = Vec::new();
        let constraint = ConstraintViolationProjection::DataTypeEvidence {
            declarations: &child,
            evidence: &child,
            comparisons: None,
            integers: Some(&child),
            definitions: None,
        };
        let primary = PrimaryNameProjection::Resolved(&child);
        let scalar = ScalarValueProjection::Resolved(&child);
        let support = ValueSupportProjection {
            value: &child,
            claims: &claims,
        };
        for object in [&constraint as &dyn WireObject, &primary, &scalar, &support] {
            assert_eq!(
                object.visit_represented_members(&mut |_, _| ControlFlow::Continue(())),
                ControlFlow::Continue(())
            );
        }
        assert_eq!(visits.get(), 0);
        assert_eq!(
            constraint.visit_represented_members(&mut |name, provider| {
                if matches!(name, WireText::Utf8("integers")) {
                    assert!(matches!(
                        project(provider, &mut |_| ControlFlow::Continue(())),
                        Ok(Projection::Completed)
                    ));
                }
                ControlFlow::Continue(())
            }),
            ControlFlow::Continue(())
        );
        assert_eq!(visits.get(), 1);
        for (object, selected_name) in [
            (&primary as &dyn WireObject, "name"),
            (&scalar as &dyn WireObject, "support"),
            (&support as &dyn WireObject, "value"),
        ] {
            assert_eq!(
                object.visit_represented_members(&mut |name, provider| {
                    if matches!(name, WireText::Utf8(actual) if actual == selected_name) {
                        assert!(matches!(
                            project(provider, &mut |_| ControlFlow::Continue(())),
                            Ok(Projection::Completed)
                        ));
                    }
                    ControlFlow::Continue(())
                }),
                ControlFlow::Continue(())
            );
        }
        assert_eq!(visits.get(), 4);
    }
}
