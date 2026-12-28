use precision_abi::{ParameterIndex, ReturnIndex};
use precision_types::{FieldIndex, FieldProperty};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Independently arbitrated part of a fact about one program element.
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
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[wire(view = FactComponentView)]
#[wire_source(error = FactComponentSourceError, constructed, buffered_error = FactComponentBufferedSourceError)]
pub enum FactComponent {
    /// Semantic shape, independent of size and field properties.
    TypeShape {},
    /// Complete type size in bits.
    TypeSize {},
    /// One property of one source-scoped field.
    Field {
        /// Stable source-local field identity.
        index: FieldIndex,
        /// Independently resolved property.
        property: FieldProperty,
    },
    /// Number of fixed parameters.
    ParameterCount {},
    /// Fixed or variadic parameter-list semantics.
    ParameterList {},
    /// One parameter, separately identified from return values.
    Parameter {
        /// Zero-based parameter identity.
        index: ParameterIndex,
    },
    /// One return value, including secondary outputs.
    Return {
        /// Zero-based return identity.
        index: ReturnIndex,
    },
    /// Bytes removed by the callee beyond the return address.
    StackCleanup {},
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn components_keep_position_and_domain_identity_through_serde() {
        let components = [
            FactComponent::Parameter {
                index: ParameterIndex::new(0),
            },
            FactComponent::Parameter {
                index: ParameterIndex::new(u32::MAX),
            },
            FactComponent::Return {
                index: ReturnIndex::new(0),
            },
            FactComponent::StackCleanup {},
            FactComponent::TypeShape {},
            FactComponent::TypeSize {},
            FactComponent::ParameterCount {},
            FactComponent::ParameterList {},
            FactComponent::Field {
                index: FieldIndex::new(0),
                property: FieldProperty::Name,
            },
            FactComponent::Field {
                index: FieldIndex::new(0),
                property: FieldProperty::Type,
            },
            FactComponent::Field {
                index: FieldIndex::new(u32::MAX),
                property: FieldProperty::Type,
            },
        ];
        let unique: std::collections::BTreeSet<_> = components.into_iter().collect();
        assert_eq!(unique.len(), components.len());
        for component in components {
            let json = serde_json::to_string(&component).unwrap();
            assert_eq!(
                serde_json::from_str::<FactComponent>(&json).unwrap(),
                component
            );
        }
        assert!(
            serde_json::from_str::<FactComponent>(r#"{"kind":"stack_cleanup","extra":1}"#).is_err()
        );
    }
}
