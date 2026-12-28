//! Certainty of a semantic read's relation to a prospective provider's output scope.
//!
//! Loaded and bounded retained certificates use the same assessment.

mod dependency_relation;
pub(crate) use dependency_relation::DependencyRelation;

use precision_claims::{NamespaceId, ReadSelector};

use super::DerivedRecipe;

/// Assesses a read against the explicit provider and its independently known recipe scope.
///
/// Unknown recipe scope leaves Fact and Enumeration unresolved, including negative and wildcard queries.
/// Selection, Policy and Unmapped reads are independent of provider output scope.
pub(crate) fn assess(
    selector: &ReadSelector,
    provider: NamespaceId,
    recipe: Option<&DerivedRecipe>,
) -> DependencyRelation {
    let relation = |depends| {
        if depends {
            DependencyRelation::Dependency
        } else {
            DependencyRelation::Independent
        }
    };
    match selector {
        ReadSelector::Upstream { namespace } => relation(*namespace == provider),
        ReadSelector::Fact { fact } => recipe.map_or(DependencyRelation::Unresolved, |recipe| {
            relation(recipe.scope.iter().any(|scope| scope.contains(*fact)))
        }),
        ReadSelector::Enumeration { input, stage, kind } => {
            recipe.map_or(DependencyRelation::Unresolved, |recipe| {
                relation(
                    recipe
                        .scope
                        .iter()
                        .any(|scope| scope.intersects(*input, *stage, *kind)),
                )
            })
        }
        ReadSelector::Unmapped { .. } | ReadSelector::Selection | ReadSelector::Policy => {
            DependencyRelation::Independent
        }
    }
}

#[cfg(test)]
mod tests {
    use precision_binary_model::{
        FileOffset, ImageStage, InputIdentity, StageAddress, VirtualAddress,
    };
    use precision_claims::{Element, FactKey, FactKind, NamespaceId, ReadSelector};

    use super::{DependencyRelation, assess};

    fn namespace(content: &[u8]) -> NamespaceId {
        NamespaceId::new(InputIdentity::of_content(content))
    }

    #[test]
    fn an_upstream_read_depends_on_its_provider_alone() {
        let provider = namespace(b"provider");
        let selector = ReadSelector::Upstream {
            namespace: provider,
        };
        assert_eq!(
            assess(&selector, provider, None),
            DependencyRelation::Dependency
        );
        assert_eq!(
            assess(&selector, namespace(b"other"), None),
            DependencyRelation::Independent
        );
    }

    #[test]
    fn reads_that_name_no_namespace_depend_on_none() {
        let provider = namespace(b"provider");
        for selector in [
            ReadSelector::Selection,
            ReadSelector::Policy,
            ReadSelector::Unmapped {
                input: InputIdentity::of_content(b"input"),
                address: VirtualAddress::new(1),
                mapping: InputIdentity::of_content(b"mapping"),
                kind: FactKind::Name,
            },
        ] {
            assert_eq!(
                assess(&selector, provider, None),
                DependencyRelation::Independent
            );
        }
    }

    #[test]
    fn unknown_provider_scope_cannot_prove_independence_of_a_scope_read() {
        let provider = namespace(b"provider");
        let selector = ReadSelector::Enumeration {
            input: None,
            stage: None,
            kind: FactKind::Name,
        };
        assert_eq!(
            assess(&selector, provider, None),
            DependencyRelation::Unresolved
        );
        let fact = ReadSelector::Fact {
            fact: FactKey::builder()
                .element(Element::new(
                    InputIdentity::of_content(b"input"),
                    StageAddress::FileImage(FileOffset::new(0)),
                ))
                .kind(FactKind::Name)
                .build(),
        };
        assert_eq!(
            assess(&fact, provider, None),
            DependencyRelation::Unresolved
        );
    }

    #[test]
    fn known_scope_proves_intersection_or_independence_for_exact_and_wildcard_queries() {
        let recipe = crate::derived::tests::support::stored_header().recipe;
        let provider = recipe.namespace().unwrap();
        for (kind, expected) in [
            (FactKind::CallTargets, DependencyRelation::Dependency),
            (FactKind::NoReturn, DependencyRelation::Independent),
        ] {
            let fact = ReadSelector::Fact {
                fact: FactKey::builder()
                    .element(Element::new(
                        recipe.request.input,
                        StageAddress::FileImage(FileOffset::new(0)),
                    ))
                    .kind(kind)
                    .build(),
            };
            assert_eq!(assess(&fact, provider, Some(&recipe)), expected);
            for (input, stage) in [
                (None, None),
                (Some(recipe.request.input), Some(ImageStage::FileImage)),
            ] {
                let selector = ReadSelector::Enumeration { input, stage, kind };
                assert_eq!(assess(&selector, provider, Some(&recipe)), expected);
            }
        }
    }
}
