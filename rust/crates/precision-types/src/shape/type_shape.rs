use super::{ArrayExtent, PrimitiveEncoding, Qualifier, RecordKind, ReferenceKind};
use crate::TypeId;
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Referenced semantic type shape; sizes, names and members are independently asserted.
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
#[wire(view = TypeShapeView)]
#[wire_source(error = TypeShapeSourceError, constructed, buffered_error = TypeShapeBufferedSourceError)]
pub enum TypeShape {
    /// Primitive semantic value.
    Primitive {
        /// Value encoding, independent of storage width.
        encoding: PrimitiveEncoding,
    },
    /// Pointer to another type.
    Pointer {
        /// Pointee identity, including incomplete or recursive types.
        target: TypeId,
    },
    /// Pointer to a data or function member of a containing type.
    MemberPointer {
        /// Containing class identity, including an incomplete declaration.
        containing_type: TypeId,
        /// Referenced data or function type.
        target: TypeId,
    },
    /// C++ reference to another type.
    Reference {
        /// Referenced type identity.
        target: TypeId,
        /// Lvalue or rvalue reference.
        category: ReferenceKind,
    },
    /// Array of another type.
    Array {
        /// Array element type.
        element: TypeId,
        /// Constant or unavailable extent.
        extent: ArrayExtent,
    },
    /// Record with separately asserted members.
    Record {
        /// Declared record category.
        category: RecordKind,
    },
    /// Enumeration with separately asserted enumerators.
    Enumeration {
        /// Underlying integer type, absent when the source leaves it unspecified.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        underlying: Option<TypeId>,
    },
    /// Named alias of another type.
    Alias {
        /// Aliased type identity.
        target: TypeId,
    },
    /// One qualifier applied to another type.
    Qualified {
        /// Qualified type identity.
        target: TypeId,
        /// Applied qualifier.
        qualifier: Qualifier,
    },
    /// Function type with independently asserted parameters, outputs and convention.
    Function {},
}

impl TypeShape {
    /// Primary referenced type, without recursively traversing its definition.
    #[must_use]
    pub const fn referenced_type(self) -> Option<TypeId> {
        match self {
            Self::Pointer { target }
            | Self::MemberPointer { target, .. }
            | Self::Reference { target, .. }
            | Self::Alias { target }
            | Self::Qualified { target, .. } => Some(target),
            Self::Array { element, .. } => Some(element),
            Self::Enumeration { underlying } => underlying,
            Self::Primitive { .. } | Self::Record { .. } | Self::Function {} => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{TypeKey, TypeNamespace};
    use precision_binary_model::ElementCount;
    #[test]
    fn every_shape_preserves_references_without_inlining_definitions() {
        let identity = TypeId::from_source(
            &TypeNamespace::new("test").unwrap(),
            &TypeKey::new("Node").unwrap(),
        );
        let shapes = [
            TypeShape::Primitive {
                encoding: PrimitiveEncoding::SignedInteger,
            },
            TypeShape::Pointer { target: identity },
            TypeShape::Reference {
                target: identity,
                category: ReferenceKind::Lvalue,
            },
            TypeShape::Array {
                element: identity,
                extent: ArrayExtent::Known {
                    count: ElementCount::new(u64::MAX),
                },
            },
            TypeShape::Record {
                category: RecordKind::Class,
            },
            TypeShape::Enumeration {
                underlying: Some(identity),
            },
            TypeShape::Alias { target: identity },
            TypeShape::Qualified {
                target: identity,
                qualifier: Qualifier::Const,
            },
            TypeShape::Function {},
        ];
        for shape in shapes {
            assert_eq!(
                serde_json::from_str::<TypeShape>(&serde_json::to_string(&shape).unwrap()).unwrap(),
                shape
            );
            let expected = match shape {
                TypeShape::Primitive { .. } | TypeShape::Record { .. } | TypeShape::Function {} => {
                    None
                }
                _ => Some(identity),
            };
            assert_eq!(shape.referenced_type(), expected);
        }
        for invalid in [
            r#"{"kind":"function","extra":1}"#,
            r#"{"kind":"pointer"}"#,
            r#"{"kind":"primitive","encoding":"made_up"}"#,
        ] {
            assert!(serde_json::from_str::<TypeShape>(invalid).is_err());
        }
    }
}
