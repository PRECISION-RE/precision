use precision_types::{FieldIndex, FieldProperty, TypeId};

use super::PrototypeAssertion;
use crate::FactComponent;

/// Fixed property identity, constraint class and redundant-wrapper normalization.
#[derive(Debug, Clone, Copy)]
pub(crate) enum DataTypeAssertionScope {
    Type,
    ObservedInteger,
    FieldObservedInteger(FieldIndex),
    Shape,
    Size,
    MinimumSize,
    FieldPresence(FieldIndex),
    FieldName(FieldIndex),
    FieldType(FieldIndex),
    FieldOffset(FieldIndex),
    FieldSize(FieldIndex),
    FieldMinimumSize(FieldIndex),
    Prototype {
        component: Option<FactComponent>,
        normalized_type: Option<TypeId>,
    },
}

impl DataTypeAssertionScope {
    /// Projects the function-type property's existing identity and wrapper rule.
    pub(crate) const fn prototype(assertion: &PrototypeAssertion) -> Self {
        Self::Prototype {
            component: assertion.fact_component(),
            normalized_type: match assertion {
                PrototypeAssertion::Type { type_id } => Some(*type_id),
                _ => None,
            },
        }
    }

    /// Independent arbitration slot of the asserted property.
    pub(crate) const fn fact_component(self) -> Option<FactComponent> {
        let (index, property) = match self {
            Self::Type | Self::ObservedInteger => return None,
            Self::Shape => return Some(FactComponent::TypeShape {}),
            Self::Size | Self::MinimumSize => return Some(FactComponent::TypeSize {}),
            Self::Prototype { component, .. } => return component,
            Self::FieldPresence(index) => (index, FieldProperty::Presence),
            Self::FieldName(index) => (index, FieldProperty::Name),
            Self::FieldType(index) | Self::FieldObservedInteger(index) => {
                (index, FieldProperty::Type)
            }
            Self::FieldOffset(index) => (index, FieldProperty::Offset),
            Self::FieldSize(index) | Self::FieldMinimumSize(index) => (index, FieldProperty::Size),
        };
        Some(FactComponent::Field { index, property })
    }

    /// Width constraint without an asserted complete replacement.
    pub(crate) const fn is_lower_bound(self) -> bool {
        matches!(self, Self::MinimumSize | Self::FieldMinimumSize(_))
    }

    /// Constraint without an independently applicable replacement declaration.
    pub(crate) const fn is_constraint_only(self) -> bool {
        self.is_lower_bound()
            || matches!(self, Self::ObservedInteger | Self::FieldObservedInteger(_))
    }

    /// Assigned type hidden by a redundant prototype wrapper.
    pub(crate) const fn normalized_type(self) -> Option<TypeId> {
        match self {
            Self::Prototype {
                normalized_type, ..
            } => normalized_type,
            _ => None,
        }
    }
}
