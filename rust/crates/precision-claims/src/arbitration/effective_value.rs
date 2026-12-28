use super::set::SetValue;
use precision_binary_model::StageAddress;
use serde::Serialize;

use super::comment_group::CommentGroup;
use super::name_support::NameSupport;
use super::primary_name::PrimaryName;
use super::scalar_value::ScalarValue;
use crate::value::{CrossReference, FunctionBody, ReturnBehavior, SwitchLayout};

/// Value of a fact slot after arbitration.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EffectiveValue {
    /// Independently resolved data assignment or type-definition property.
    DataType {
        /// Semantic assertion and its independent property identity.
        assertion: ScalarValue<crate::DataTypeAssertion>,
    },
    /// Independently resolved address-bound prototype component.
    Prototype {
        /// Parameter, output, function type or parameter-list assertion.
        assertion: ScalarValue<crate::PrototypeAssertion>,
    },
    /// One convention component and any exact common mapping of tied locations.
    CallingConvention {
        /// Effective assertion or retained unresolved candidates.
        assertion: ScalarValue<crate::ConventionAssertion>,
        /// Known bits shared by every tied storage assertion.
        #[serde(skip_serializing_if = "Option::is_none")]
        common_storage: Option<super::ValueSupport<precision_abi::ValueStorage>>,
    },
    /// Effective interpretation of the table at one dispatch.
    SwitchLayout {
        /// Winning layout or unresolved competing interpretations.
        layout: ScalarValue<SwitchLayout>,
    },
    /// Switch destination membership, independent of any layout disagreement.
    SwitchTargets {
        /// Included, excluded and unresolved destinations with support.
        targets: SetValue<StageAddress>,
    },
    /// Typed reference memberships with support and individual human removals.
    CrossReferences {
        /// Included, excluded and unresolved typed edges.
        references: SetValue<CrossReference>,
    },
    /// Target membership with retained evidence and closed-set certification.
    CallTargets {
        /// Included, excluded and unresolved proposed targets.
        targets: SetValue<StageAddress>,
    },
    /// Effective function coverage at one entry.
    FunctionBoundaries {
        /// Winning body or unresolved competing coverages.
        body: ScalarValue<FunctionBody>,
    },
    /// Return property after refutation-aware arbitration.
    NoReturn {
        /// Effective property or unresolved competing assertions.
        behavior: ScalarValue<ReturnBehavior>,
    },
    /// The names of an element.
    Name {
        /// The primary name.
        primary: PrimaryName,
        /// The other names kept for the element, sorted by name; none equals the primary name.
        aliases: Vec<NameSupport>,
    },
    /// The comments of an element.
    Comments {
        /// The kept comments, grouped by source class, the best ranked group first.
        groups: Vec<CommentGroup>,
    },
}

impl EffectiveValue {
    /// Borrows the immutable wire representation.
    #[must_use]
    pub fn wire_view(&self) -> super::effective_value_view::EffectiveValueView<'_> {
        super::effective_value_view::EffectiveValueView::new(self)
    }

    fn projection(&self) -> super::effective_value_projection::EffectiveValueProjection<'_> {
        use super::effective_value_projection::EffectiveValueProjection as Projection;
        match self {
            Self::DataType { assertion } => Projection::DataType(assertion),
            Self::Prototype { assertion } => Projection::Prototype(assertion),
            Self::CallingConvention {
                assertion,
                common_storage,
            } => Projection::CallingConvention {
                assertion,
                common_storage: common_storage
                    .as_ref()
                    .map(|value| value as &dyn precision_wire_model::WireValue),
            },
            Self::SwitchLayout { layout } => Projection::SwitchLayout(layout),
            Self::SwitchTargets { targets } => Projection::SwitchTargets(targets),
            Self::CrossReferences { references } => Projection::CrossReferences(references),
            Self::CallTargets { targets } => Projection::CallTargets(targets),
            Self::FunctionBoundaries { body } => Projection::FunctionBoundaries(body),
            Self::NoReturn { behavior } => Projection::NoReturn(behavior),
            Self::Name { primary, aliases } => Projection::Name { primary, aliases },
            Self::Comments { groups } => Projection::Comments(groups),
        }
    }

    /// Exact resolved non-returning support; absence and ties supply no such proof.
    #[must_use]
    pub fn proves_no_return(&self) -> bool {
        matches!(self, Self::NoReturn { behavior } if behavior.proves_no_return())
    }
}

impl precision_wire_model::WireValue for EffectiveValue {
    fn visit_root(
        &self,
        visitor: &mut precision_wire_model::NodeVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        precision_wire_model::WireValue::visit_root(&self.projection(), visitor)
    }
}

impl precision_wire_model::WireObject for EffectiveValue {
    fn visit_members(
        &self,
        visitor: &mut precision_wire_model::MemberVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        precision_wire_model::WireObject::visit_members(&self.projection(), visitor)
    }
    fn visit_represented_members(
        &self,
        visitor: &mut precision_wire_model::RepresentedMemberVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        precision_wire_model::WireObject::visit_represented_members(&self.projection(), visitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ClaimId, ValueSupport};

    #[test]
    fn non_returning_proof_requires_one_effective_resolved_behavior() {
        let supported = |value| {
            ValueSupport::builder()
                .value(value)
                .claims(vec![ClaimId::from_digest([1; 32])])
                .build()
        };
        let cases = [
            (ScalarValue::Absent, false),
            (
                ScalarValue::Unresolved {
                    candidates: vec![
                        supported(ReturnBehavior::Returns),
                        supported(ReturnBehavior::DoesNotReturn),
                    ],
                },
                false,
            ),
            (
                ScalarValue::Resolved {
                    support: supported(ReturnBehavior::Returns),
                },
                false,
            ),
            (
                ScalarValue::Resolved {
                    support: supported(ReturnBehavior::DoesNotReturn),
                },
                true,
            ),
        ];
        for (behavior, expected) in cases {
            assert_eq!(
                EffectiveValue::NoReturn { behavior }.proves_no_return(),
                expected
            );
        }
    }
}
