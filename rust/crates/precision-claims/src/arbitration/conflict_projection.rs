use precision_wire_model::{
    MemberVisitor, NodeVisitor, WireNode, WireObject, WireText, WireValue, visit_child,
};

use super::{ConflictCategory, ConflictId, ConflictMember};
use crate::{ClaimId, FactKey};

/// Borrowed conflict fields shared by owned and scoped outcomes.
#[derive(Debug)]
pub(super) struct ConflictProjection<'a> {
    pub(super) id: ConflictId,
    pub(super) fact: FactKey,
    pub(super) category: ConflictCategory,
    pub(super) outcome: &'a dyn WireValue,
    pub(super) claims: &'a Vec<ClaimId>,
    pub(super) constraint: Option<&'a dyn WireValue>,
    pub(super) member: Option<&'a ConflictMember>,
}

impl WireValue for ConflictProjection<'_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> std::ops::ControlFlow<()> {
        visitor(WireNode::Object(self))
    }
}
impl WireObject for ConflictProjection<'_> {
    fn visit_members(&self, visitor: &mut MemberVisitor<'_>) -> std::ops::ControlFlow<()> {
        self.visit_represented_members(&mut |name, value| {
            visit_child(value, &mut |node| visitor(name, node))
        })
    }
    fn visit_represented_members(
        &self,
        visitor: &mut precision_wire_model::RepresentedMemberVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        visitor(WireText::Utf8("id"), &self.id)?;
        visitor(WireText::Utf8("fact"), &self.fact)?;
        visitor(WireText::Utf8("category"), &self.category)?;
        visitor(WireText::Utf8("outcome"), self.outcome)?;
        visitor(WireText::Utf8("claims"), self.claims)?;
        if let Some(constraint) = self.constraint {
            visitor(WireText::Utf8("constraint"), constraint)?;
        }
        if let Some(member) = self.member {
            visitor(WireText::Utf8("member"), member)?;
        }
        std::ops::ControlFlow::Continue(())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::ops::ControlFlow;

    use precision_binary_model::{InputIdentity, StageAddress, VirtualAddress};
    use precision_wire_model::{
        NodeVisitor, Projection, WireNode, WireObject, WireText, WireValue, project,
    };

    use super::{ConflictCategory, ConflictId, ConflictProjection, FactKey};
    use crate::{Element, FactKind};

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
    fn conflict_and_property_replay_leave_unselected_providers_untouched() {
        let fact = FactKey::builder()
            .element(Element::new(
                InputIdentity::of_content(b"image"),
                StageAddress::RuntimeImage(VirtualAddress::new(1)),
            ))
            .kind(FactKind::Name)
            .build();
        let category = ConflictCategory::EvidenceDisagreement;
        let claims = Vec::new();
        let outcome_visits = Cell::new(0);
        let constraint_visits = Cell::new(0);
        let outcome = Child {
            visits: &outcome_visits,
            delivers: true,
        };
        let constraint = Child {
            visits: &constraint_visits,
            delivers: false,
        };
        let conflict = ConflictProjection {
            id: ConflictId::derive(&fact, category, &claims),
            fact,
            category,
            outcome: &outcome,
            claims: &claims,
            constraint: Some(&constraint),
            member: None,
        };
        let property = super::super::constraint::ResolvedPropertyProjection {
            fact,
            support: &outcome,
        };
        for object in [&conflict as &dyn WireObject, &property as &dyn WireObject] {
            assert_eq!(
                object.visit_represented_members(&mut |_, _| ControlFlow::Continue(())),
                ControlFlow::Continue(())
            );
        }
        assert_eq!((outcome_visits.get(), constraint_visits.get()), (0, 0));
        assert_eq!(
            property.visit_represented_members(&mut |name, provider| {
                if matches!(name, WireText::Utf8("support")) {
                    assert!(matches!(
                        project(provider, &mut |_| ControlFlow::Continue(())),
                        Ok(Projection::Completed)
                    ));
                }
                ControlFlow::Continue(())
            }),
            ControlFlow::Continue(())
        );
        assert_eq!((outcome_visits.get(), constraint_visits.get()), (1, 0));
        assert_eq!(
            conflict.visit_represented_members(&mut |name, provider| {
                if matches!(name, WireText::Utf8("constraint")) {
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
        assert_eq!((outcome_visits.get(), constraint_visits.get()), (1, 1));
    }
}
