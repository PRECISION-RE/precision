use precision_binary_model::BitCount;
use precision_types::{FieldIndex, FieldName, FieldPresence, IntegerValue, TypeId, TypeShape};

use super::{DataTypeAssertion, PrototypeAssertion};

/// Borrowed semantic fields shared by owned and scoped data assertions.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    serde::Serialize,
    precision_wire_model_derive::WireModel,
)]
#[serde(tag = "component", rename_all = "snake_case")]
#[wire(view = DataTypeAssertionBorrowedWireView)]
pub(crate) enum DataTypeAssertionBorrowed<'a> {
    Type {
        type_id: TypeId,
    },
    ObservedInteger {
        value: &'a IntegerValue,
    },
    FieldObservedInteger {
        index: FieldIndex,
        value: &'a IntegerValue,
    },
    Shape {
        shape: TypeShape,
    },
    Size {
        bits: BitCount,
    },
    MinimumSize {
        bits: BitCount,
    },
    FieldPresence {
        index: FieldIndex,
        presence: FieldPresence,
    },
    FieldName {
        index: FieldIndex,
        name: &'a FieldName,
    },
    FieldType {
        index: FieldIndex,
        type_id: TypeId,
    },
    FieldOffset {
        index: FieldIndex,
        bits: BitCount,
    },
    FieldSize {
        index: FieldIndex,
        bits: BitCount,
    },
    FieldMinimumSize {
        index: FieldIndex,
        bits: BitCount,
    },
    Prototype {
        assertion: PrototypeAssertion,
    },
}

impl<'a> From<&'a DataTypeAssertion> for DataTypeAssertionBorrowed<'a> {
    fn from(value: &'a DataTypeAssertion) -> Self {
        Self::from_ref(value)
    }
}

impl<'a> DataTypeAssertionBorrowed<'a> {
    /// Borrows semantic fields without copying variable payloads.
    pub(crate) const fn from_ref(value: &'a DataTypeAssertion) -> Self {
        match value {
            DataTypeAssertion::Type { type_id } => Self::Type { type_id: *type_id },
            DataTypeAssertion::ObservedInteger { value } => Self::ObservedInteger { value },
            DataTypeAssertion::FieldObservedInteger { index, value } => {
                Self::FieldObservedInteger {
                    index: *index,
                    value,
                }
            }
            DataTypeAssertion::Shape { shape } => Self::Shape { shape: *shape },
            DataTypeAssertion::Size { bits } => Self::Size { bits: *bits },
            DataTypeAssertion::MinimumSize { bits } => Self::MinimumSize { bits: *bits },
            DataTypeAssertion::FieldPresence { index, presence } => Self::FieldPresence {
                index: *index,
                presence: *presence,
            },
            DataTypeAssertion::FieldName { index, name } => Self::FieldName {
                index: *index,
                name,
            },
            DataTypeAssertion::FieldType { index, type_id } => Self::FieldType {
                index: *index,
                type_id: *type_id,
            },
            DataTypeAssertion::FieldOffset { index, bits } => Self::FieldOffset {
                index: *index,
                bits: *bits,
            },
            DataTypeAssertion::FieldSize { index, bits } => Self::FieldSize {
                index: *index,
                bits: *bits,
            },
            DataTypeAssertion::FieldMinimumSize { index, bits } => Self::FieldMinimumSize {
                index: *index,
                bits: *bits,
            },
            DataTypeAssertion::Prototype { assertion } => Self::Prototype {
                assertion: *assertion,
            },
        }
    }

    pub(crate) const fn scope(self) -> super::DataTypeAssertionScope {
        use super::DataTypeAssertionScope as Scope;
        match self {
            Self::Type { .. } => Scope::Type,
            Self::ObservedInteger { .. } => Scope::ObservedInteger,
            Self::FieldObservedInteger { index, .. } => Scope::FieldObservedInteger(index),
            Self::Shape { .. } => Scope::Shape,
            Self::Size { .. } => Scope::Size,
            Self::MinimumSize { .. } => Scope::MinimumSize,
            Self::FieldPresence { index, .. } => Scope::FieldPresence(index),
            Self::FieldName { index, .. } => Scope::FieldName(index),
            Self::FieldType { index, .. } => Scope::FieldType(index),
            Self::FieldOffset { index, .. } => Scope::FieldOffset(index),
            Self::FieldSize { index, .. } => Scope::FieldSize(index),
            Self::FieldMinimumSize { index, .. } => Scope::FieldMinimumSize(index),
            Self::Prototype { assertion } => Scope::prototype(&assertion),
        }
    }

    pub(crate) const fn referenced_type(self) -> Option<TypeId> {
        match self {
            Self::Type { type_id } | Self::FieldType { type_id, .. } => Some(type_id),
            Self::Prototype { assertion } => assertion.referenced_type(),
            _ => None,
        }
    }

    pub(crate) const fn observed_integer(self) -> Option<&'a IntegerValue> {
        match self {
            Self::ObservedInteger { value } | Self::FieldObservedInteger { value, .. } => {
                Some(value)
            }
            _ => None,
        }
    }

    pub(crate) const fn fact_component(self) -> Option<crate::FactComponent> {
        self.scope().fact_component()
    }

    pub(crate) fn contradicts(self, other: Self) -> bool {
        if self.fact_component() != other.fact_component() {
            return false;
        }
        match (self, other) {
            (Self::Size { bits }, Self::Size { bits: other })
            | (Self::FieldSize { bits, .. }, Self::FieldSize { bits: other, .. })
            | (Self::FieldOffset { bits, .. }, Self::FieldOffset { bits: other, .. }) => {
                bits != other
            }
            (Self::MinimumSize { bits }, Self::Size { bits: other })
            | (Self::FieldMinimumSize { bits, .. }, Self::FieldSize { bits: other, .. }) => {
                bits > other
            }
            (Self::Size { bits }, Self::MinimumSize { bits: other })
            | (Self::FieldSize { bits, .. }, Self::FieldMinimumSize { bits: other, .. }) => {
                bits < other
            }
            (
                Self::FieldPresence { presence, .. },
                Self::FieldPresence {
                    presence: other, ..
                },
            ) => presence != other,
            (Self::Prototype { assertion }, Self::Prototype { assertion: other }) => {
                assertion.contradicts(&other)
            }
            _ => false,
        }
    }

    /// Compares variable payloads under the original checkpoint.
    pub(crate) fn compare_checked<E>(
        self,
        other: Self,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<std::cmp::Ordering, E> {
        checkpoint()?;
        match (self, other) {
            (Self::ObservedInteger { value: left }, Self::ObservedInteger { value: right }) => {
                left.compare_checked(right, checkpoint)
            }
            (
                Self::FieldObservedInteger {
                    index: left_index,
                    value: left,
                },
                Self::FieldObservedInteger {
                    index: right_index,
                    value: right,
                },
            ) => {
                let order = left_index.cmp(&right_index);
                if order == std::cmp::Ordering::Equal {
                    left.compare_checked(right, checkpoint)
                } else {
                    Ok(order)
                }
            }
            (
                Self::FieldName {
                    index: left_index,
                    name: left,
                },
                Self::FieldName {
                    index: right_index,
                    name: right,
                },
            ) => {
                let order = left_index.cmp(&right_index);
                if order == std::cmp::Ordering::Equal {
                    left.compare_checked(right, checkpoint)
                } else {
                    Ok(order)
                }
            }
            _ => Ok(self.cmp(&other)),
        }
    }
}
