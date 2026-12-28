use std::ops::ControlFlow;

use precision_wire_model::{
    MemberVisitor, RepresentedMemberVisitor, WireNode, WireObject, WireText, WireValue,
};

use crate::RunAttestation;

impl WireValue for RunAttestation {
    fn visit_root(
        &self,
        visitor: &mut ::precision_wire_model::NodeVisitor<'_>,
    ) -> ::std::ops::ControlFlow<()> {
        visitor(WireNode::Object(self))
    }
}

impl WireObject for RunAttestation {
    fn visit_members(&self, visitor: &mut MemberVisitor<'_>) -> ControlFlow<()> {
        for (bound, limit) in self.iter() {
            ::precision_wire_model::visit_child(&limit, &mut |node| {
                visitor(WireText::Utf8(bound.name()), node)
            })?;
        }
        ControlFlow::Continue(())
    }

    fn visit_represented_members(
        &self,
        visitor: &mut RepresentedMemberVisitor<'_>,
    ) -> ControlFlow<()> {
        super::represented_bounds::visit_represented_bounds(self.iter(), visitor)
    }
}

#[cfg(test)]
mod tests {
    use strum::IntoEnumIterator;

    use super::{ControlFlow, RunAttestation, WireNode, WireObject, WireText};
    use crate::{IdentityBounds, ResourceBound, ResourceLimit};

    #[test]
    fn represented_bounds_project_only_selected_limits() {
        let attestation = RunAttestation::new(
            ResourceBound::iter()
                .take(2)
                .map(|bound| (bound, ResourceLimit::new(7))),
        );
        let identity = IdentityBounds::new(
            ResourceBound::iter()
                .take(2)
                .map(|bound| (bound, ResourceLimit::new(7))),
        );
        let expected = attestation
            .iter()
            .map(|(bound, _)| bound.name().to_owned())
            .collect::<Vec<_>>();
        for bounds in [
            &attestation as &dyn WireObject,
            &identity as &dyn WireObject,
        ] {
            super::super::resource_limit::ROOT_VISITS.with(|visits| visits.set(0));
            let mut names = Vec::new();
            assert_eq!(
                bounds.visit_represented_members(&mut |name, _| {
                    let WireText::Utf8(name) = name else {
                        panic!("registry name is UTF-8")
                    };
                    names.push(name.to_owned());
                    ControlFlow::Continue(())
                }),
                ControlFlow::Continue(())
            );
            assert_eq!(names, expected);
            super::super::resource_limit::ROOT_VISITS.with(|visits| assert_eq!(visits.get(), 0));

            let mut position = 0;
            assert_eq!(
                bounds.visit_represented_members(&mut |_, value| {
                    if position == 1 {
                        assert!(matches!(
                            precision_wire_model::project(value, &mut |node| {
                                assert!(matches!(node, WireNode::Text(_)));
                                ControlFlow::Continue(())
                            }),
                            Ok(precision_wire_model::Projection::Completed)
                        ));
                    }
                    position += 1;
                    ControlFlow::Continue(())
                }),
                ControlFlow::Continue(())
            );
            assert_eq!(position, 2);
            super::super::resource_limit::ROOT_VISITS.with(|visits| assert_eq!(visits.get(), 1));
        }
    }

    #[test]
    fn actual_registry_attestation_members_match_serde_and_keep_registry_traversal() {
        let limits = [0, 1, 9_007_199_254_740_992, u64::MAX];
        let attestation = RunAttestation::new(
            ResourceBound::iter()
                .enumerate()
                .map(|(index, bound)| (bound, ResourceLimit::new(limits[index % limits.len()]))),
        );
        let expected = serde_json::to_value(&attestation).unwrap();
        for _ in 0..2 {
            let mut members = serde_json::Map::new();
            let mut names = Vec::new();
            assert_eq!(
                attestation.visit_members(&mut |name, value| {
                    let WireText::Utf8(name) = name else {
                        panic!("registry name is UTF-8")
                    };
                    let WireNode::Text(WireText::Characters(limit)) = value else {
                        panic!("limit is decimal text")
                    };
                    let mut text = String::new();
                    assert_eq!(
                        limit.visit_characters(&mut |character| {
                            text.push(character);
                            ControlFlow::Continue(())
                        }),
                        ControlFlow::Continue(())
                    );
                    assert_eq!(text.len(), limit.utf8_len());
                    assert!(
                        members
                            .insert(name.to_owned(), serde_json::Value::String(text))
                            .is_none()
                    );
                    names.push(name.to_owned());
                    ControlFlow::Continue(())
                }),
                ControlFlow::Continue(())
            );
            assert_eq!(serde_json::Value::Object(members), expected);
            let registry_names: Vec<_> =
                attestation.iter().map(|(bound, _)| bound.name()).collect();
            assert_eq!(names, registry_names);
            assert!(names.iter().all(|name| name.is_ascii()));
            let mut canonical_names = names.clone();
            canonical_names.sort_unstable();
            assert_ne!(names, canonical_names);
        }
        let mut visits = 0;
        assert_eq!(
            attestation.visit_members(&mut |_, _| {
                visits += 1;
                ControlFlow::Break(())
            }),
            ControlFlow::Break(())
        );
        assert_eq!(visits, 1);
        assert_eq!(
            RunAttestation::default().visit_members(&mut |_, _| panic!("empty attestation")),
            ControlFlow::Continue(())
        );
    }
}
