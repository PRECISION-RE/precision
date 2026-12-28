use crate::FactComponent;
use precision_abi::{ParameterIndex, ReturnIndex};
use precision_binary_model::ElementCount;
use precision_types::{ParameterListKind, TypeId};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Independently asserted function type references and parameter-list semantics.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    WireModel,
    WireSource,
)]
#[serde(tag = "component", rename_all = "snake_case", deny_unknown_fields)]
#[wire(view = PrototypeAssertionView)]
#[wire_source(error = PrototypeAssertionSourceError, constructed, buffered_error = PrototypeAssertionBufferedSourceError)]
pub enum PrototypeAssertion {
    /// Referenced function type, whose definition remains independently resolvable.
    Type {
        /// Source-scoped semantic identity.
        type_id: TypeId,
    },
    /// Semantic type of one parameter.
    ParameterType {
        /// Zero-based parameter identity.
        index: ParameterIndex,
        /// Referenced parameter type.
        type_id: TypeId,
    },
    /// Semantic type of one output, including secondary outputs.
    ReturnType {
        /// Zero-based output identity.
        index: ReturnIndex,
        /// Referenced output type.
        type_id: TypeId,
    },
    /// Exact number of fixed parameters.
    ParameterCount {
        /// Zero permits a parameterless declaration.
        count: ElementCount,
    },
    /// Whether additional arguments follow the fixed parameters.
    ParameterList {
        /// Fixed or variadic declaration.
        kind: ParameterListKind,
    },
}
impl PrototypeAssertion {
    /// Assigned function, parameter or output type identity.
    #[must_use]
    pub const fn referenced_type(&self) -> Option<TypeId> {
        match self {
            Self::Type { type_id }
            | Self::ParameterType { type_id, .. }
            | Self::ReturnType { type_id, .. } => Some(*type_id),
            Self::ParameterCount { .. } | Self::ParameterList { .. } => None,
        }
    }

    /// Independent fact slot; the referenced function type uses the whole-element slot.
    #[must_use]
    pub const fn fact_component(&self) -> Option<FactComponent> {
        match self {
            Self::Type { .. } => None,
            Self::ParameterType { index, .. } => Some(FactComponent::Parameter { index: *index }),
            Self::ReturnType { index, .. } => Some(FactComponent::Return { index: *index }),
            Self::ParameterCount { .. } => Some(FactComponent::ParameterCount {}),
            Self::ParameterList { .. } => Some(FactComponent::ParameterList {}),
        }
    }
    /// Numeric or parameter-list contradiction; distinct source identities alone prove no incompatibility.
    #[must_use]
    pub fn contradicts(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::ParameterCount { count }, Self::ParameterCount { count: other }) => {
                count != other
            }
            (Self::ParameterList { kind }, Self::ParameterList { kind: other }) => kind != other,
            (
                Self::Type { .. }
                | Self::ParameterType { .. }
                | Self::ReturnType { .. }
                | Self::ParameterCount { .. }
                | Self::ParameterList { .. },
                _,
            ) => false,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prototype_parts_keep_separate_identities_without_asserting_type_equivalence() {
        let type_id = TypeId::from_digest([1; 32]);
        let parts = [
            PrototypeAssertion::Type { type_id },
            PrototypeAssertion::ParameterType {
                index: ParameterIndex::new(0),
                type_id,
            },
            PrototypeAssertion::ReturnType {
                index: ReturnIndex::new(0),
                type_id,
            },
            PrototypeAssertion::ParameterCount {
                count: ElementCount::new(0),
            },
            PrototypeAssertion::ParameterList {
                kind: ParameterListKind::Variadic,
            },
        ];
        let slots: std::collections::BTreeSet<_> = parts
            .iter()
            .map(PrototypeAssertion::fact_component)
            .collect();
        assert_eq!(slots.len(), 5);
        for part in parts {
            assert_eq!(
                serde_json::from_str::<PrototypeAssertion>(&serde_json::to_string(&part).unwrap())
                    .unwrap(),
                part
            );
            assert!(!part.contradicts(&part));
        }
        assert!(
            PrototypeAssertion::ParameterCount {
                count: ElementCount::new(0)
            }
            .contradicts(&PrototypeAssertion::ParameterCount {
                count: ElementCount::new(1)
            })
        );
        assert!(
            !PrototypeAssertion::Type { type_id }.contradicts(&PrototypeAssertion::Type {
                type_id: TypeId::from_digest([2; 32]),
            })
        );
        assert!(
            serde_json::from_str::<PrototypeAssertion>(
                r#"{"component":"parameter_count","count":0}"#
            )
            .is_err()
        );
        assert!(
            serde_json::from_str::<PrototypeAssertion>(
                r#"{"component":"parameter_list","kind":"fixed","extra":1}"#
            )
            .is_err()
        );
    }
}
