use super::{DataTypeAssertionScope, PrototypeAssertion};
use crate::FactComponent;
use precision_binary_model::BitCount;
use precision_types::{FieldIndex, FieldName, FieldPresence, IntegerValue, TypeId, TypeShape};
use precision_wire_model_derive::WireSource;
use serde::{Deserialize, Serialize};

/// Independent type-definition and data-layout assertions, including lower-bound observations.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, WireSource)]
#[serde(tag = "component", rename_all = "snake_case", deny_unknown_fields)]
#[wire_source(error = DataTypeAssertionSourceError, constructed, borrowed, buffered_error = DataTypeAssertionBufferedSourceError)]
pub enum DataTypeAssertion {
    /// Referenced type of a data entity.
    Type {
        /// Source-scoped semantic identity.
        type_id: TypeId,
    },
    /// Observed mathematical integer constraining the assigned type.
    ObservedInteger {
        /// Exact decoded semantic value.
        value: IntegerValue,
    },
    /// Observed mathematical integer constraining one field's type.
    FieldObservedInteger {
        /// Source-local field identity.
        index: FieldIndex,
        /// Exact decoded semantic value.
        value: IntegerValue,
    },
    /// Semantic shape, independent of sizes and fields.
    Shape {
        /// Referenced type shape.
        shape: TypeShape,
    },
    /// Exact complete type width.
    Size {
        /// Width in bits; zero remains representable.
        bits: BitCount,
    },
    /// Observed or proven minimum width, without claiming a complete size.
    MinimumSize {
        /// Required width in bits.
        bits: BitCount,
    },
    /// Explicit field presence or removal.
    FieldPresence {
        /// Source-local field identity.
        index: FieldIndex,
        /// Membership assertion.
        presence: FieldPresence,
    },
    /// Field display name, independent of identity and layout.
    FieldName {
        /// Source-local field identity.
        index: FieldIndex,
        /// Bounded name.
        name: FieldName,
    },
    /// Referenced semantic type of one field.
    FieldType {
        /// Source-local field identity.
        index: FieldIndex,
        /// Referenced type.
        type_id: TypeId,
    },
    /// Bit displacement of one field from the record's start.
    FieldOffset {
        /// Source-local field identity.
        index: FieldIndex,
        /// Bit displacement, including packed and bit fields.
        bits: BitCount,
    },
    /// Exact field width, independent of its type and offset.
    FieldSize {
        /// Source-local field identity.
        index: FieldIndex,
        /// Width in bits.
        bits: BitCount,
    },
    /// Observed or proven minimum field width.
    FieldMinimumSize {
        /// Source-local field identity.
        index: FieldIndex,
        /// Required width in bits.
        bits: BitCount,
    },
    /// Components of an address-independent function type definition.
    Prototype {
        /// Independently asserted prototype component.
        assertion: PrototypeAssertion,
    },
}
impl DataTypeAssertion {
    /// Borrows the immutable wire representation.
    #[must_use]
    pub fn wire_view(&self) -> super::data_type_assertion_view::DataTypeAssertionView<'_> {
        super::data_type_assertion_view::DataTypeAssertionView::new(self)
    }

    /// Compares assertion values with checkpoints inside variable-length content.
    ///
    /// # Errors
    /// The original checkpoint refusal.
    pub fn compare_checked<E>(
        &self,
        other: &Self,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<std::cmp::Ordering, E> {
        super::DataTypeAssertionBorrowed::from(self)
            .compare_checked(super::DataTypeAssertionBorrowed::from(other), checkpoint)
    }

    /// Fixed semantic facts independent of retained assertion payloads.
    pub(crate) const fn scope(&self) -> DataTypeAssertionScope {
        super::DataTypeAssertionBorrowed::from_ref(self).scope()
    }

    /// Assigned or member type identity, absent for numeric and descriptive properties.
    #[must_use]
    pub const fn referenced_type(&self) -> Option<TypeId> {
        super::DataTypeAssertionBorrowed::from_ref(self).referenced_type()
    }

    /// Canonical assigned type, independent of a redundant prototype wrapper.
    pub(crate) fn normalize(&mut self) {
        if let Some(type_id) = self.scope().normalized_type() {
            *self = Self::Type { type_id };
        }
    }

    /// Independent property slot; exact and minimum widths constrain the same slot.
    #[must_use]
    pub const fn fact_component(&self) -> Option<FactComponent> {
        self.scope().fact_component()
    }
    /// A lower bound refutes an incompatible declaration without supplying its replacement.
    #[must_use]
    pub const fn is_lower_bound(&self) -> bool {
        self.scope().is_lower_bound()
    }
    /// Observations constrain declarations without supplying a replacement type or size.
    #[must_use]
    pub const fn is_constraint_only(&self) -> bool {
        self.scope().is_constraint_only()
    }
    /// Decoded mathematical value, absent for declarations and layout constraints.
    #[must_use]
    pub const fn observed_integer(&self) -> Option<&IntegerValue> {
        super::DataTypeAssertionBorrowed::from_ref(self).observed_integer()
    }
    /// Contradictory numeric layout or membership, without inferring equivalence from type identifiers.
    #[must_use]
    pub fn contradicts(&self, other: &Self) -> bool {
        super::DataTypeAssertionBorrowed::from_ref(self)
            .contradicts(super::DataTypeAssertionBorrowed::from_ref(other))
    }
}

impl PartialOrd for DataTypeAssertion {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for DataTypeAssertion {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        super::DataTypeAssertionBorrowed::from(self)
            .cmp(&super::DataTypeAssertionBorrowed::from(other))
    }
}

impl precision_wire_model::WireValue for DataTypeAssertion {
    fn visit_root(
        &self,
        visitor: &mut precision_wire_model::NodeVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        precision_wire_model::WireValue::visit_root(
            &super::DataTypeAssertionBorrowed::from(self),
            visitor,
        )
    }
}

impl precision_wire_model::WireObject for DataTypeAssertion {
    fn visit_members(
        &self,
        visitor: &mut precision_wire_model::MemberVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        precision_wire_model::WireObject::visit_members(
            &super::DataTypeAssertionBorrowed::from(self),
            visitor,
        )
    }
    fn visit_represented_members(
        &self,
        visitor: &mut precision_wire_model::RepresentedMemberVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        precision_wire_model::WireObject::visit_represented_members(
            &super::DataTypeAssertionBorrowed::from(self),
            visitor,
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checked_assertion_order_matches_all_semantic_variants() {
        use precision_types::{PrimitiveEncoding, TypeShape};

        let index = FieldIndex::new(0);
        let type_id = TypeId::from_digest([1; 32]);
        let integer = IntegerValue::from_signed_bytes_be(&[1; 32]);
        let assertions = [
            DataTypeAssertion::Type { type_id },
            DataTypeAssertion::ObservedInteger {
                value: integer.clone(),
            },
            DataTypeAssertion::FieldObservedInteger {
                index,
                value: integer,
            },
            DataTypeAssertion::Shape {
                shape: TypeShape::Primitive {
                    encoding: PrimitiveEncoding::SignedInteger,
                },
            },
            DataTypeAssertion::Size {
                bits: BitCount::new(8),
            },
            DataTypeAssertion::MinimumSize {
                bits: BitCount::new(8),
            },
            DataTypeAssertion::FieldPresence {
                index,
                presence: FieldPresence::Present,
            },
            DataTypeAssertion::FieldName {
                index,
                name: FieldName::new("field").unwrap(),
            },
            DataTypeAssertion::FieldType { index, type_id },
            DataTypeAssertion::FieldOffset {
                index,
                bits: BitCount::new(8),
            },
            DataTypeAssertion::FieldSize {
                index,
                bits: BitCount::new(8),
            },
            DataTypeAssertion::FieldMinimumSize {
                index,
                bits: BitCount::new(8),
            },
            DataTypeAssertion::Prototype {
                assertion: PrototypeAssertion::ParameterCount {
                    count: precision_binary_model::ElementCount::new(1),
                },
            },
        ];
        for (left_index, left) in assertions.iter().enumerate() {
            for (right_index, right) in assertions.iter().enumerate() {
                assert_eq!(left.cmp(right), left_index.cmp(&right_index));
                assert_eq!(
                    left.compare_checked(right, &mut || Ok::<_, std::convert::Infallible>(()))
                        .unwrap(),
                    left.cmp(right)
                );
            }
        }
        let mut calls = 0;
        let value = &assertions[1];
        value
            .compare_checked(value, &mut || {
                calls += 1;
                Ok::<_, ()>(())
            })
            .unwrap();
        for stop_at in 1..=calls {
            let mut reached = 0;
            let stopped = value.compare_checked(value, &mut || {
                reached += 1;
                if reached == stop_at { Err(()) } else { Ok(()) }
            });
            assert_eq!(stopped, Err(()));
        }
    }
    #[test]
    fn lower_bounds_refute_only_proven_incompatible_sizes_in_the_same_slot() {
        let minimum = DataTypeAssertion::MinimumSize {
            bits: BitCount::new(64),
        };
        assert!(minimum.is_lower_bound());
        assert!(minimum.contradicts(&DataTypeAssertion::Size {
            bits: BitCount::new(32)
        }));
        assert!(!minimum.contradicts(&DataTypeAssertion::Size {
            bits: BitCount::new(64)
        }));
        assert!(!minimum.contradicts(&DataTypeAssertion::Size {
            bits: BitCount::new(128)
        }));
        assert!(!minimum.contradicts(&DataTypeAssertion::MinimumSize {
            bits: BitCount::new(128)
        }));
        let field = DataTypeAssertion::FieldMinimumSize {
            index: FieldIndex::new(0),
            bits: BitCount::new(64),
        };
        assert!(field.contradicts(&DataTypeAssertion::FieldSize {
            index: FieldIndex::new(0),
            bits: BitCount::new(32)
        }));
        assert!(!field.contradicts(&DataTypeAssertion::FieldSize {
            index: FieldIndex::new(1),
            bits: BitCount::new(32)
        }));
        assert!(!field.contradicts(&DataTypeAssertion::FieldOffset {
            index: FieldIndex::new(0),
            bits: BitCount::new(32)
        }));
    }
    #[test]
    fn observed_integers_are_constraint_only_in_the_corresponding_type_slot() {
        let integer = IntegerValue::from_signed_bytes_be(&[255, 127]);
        for assertion in [
            DataTypeAssertion::ObservedInteger {
                value: integer.clone(),
            },
            DataTypeAssertion::FieldObservedInteger {
                index: FieldIndex::new(5),
                value: integer.clone(),
            },
        ] {
            assert!(assertion.is_constraint_only());
            assert!(!assertion.is_lower_bound());
            assert_eq!(assertion.referenced_type(), None);
            assert_eq!(assertion.observed_integer(), Some(&integer));
            let corresponding = match assertion {
                DataTypeAssertion::FieldObservedInteger { index, .. } => {
                    DataTypeAssertion::FieldType {
                        index,
                        type_id: TypeId::from_digest([1; 32]),
                    }
                }
                _ => DataTypeAssertion::Type {
                    type_id: TypeId::from_digest([1; 32]),
                },
            };
            assert_eq!(assertion.fact_component(), corresponding.fact_component());
            assert_eq!(
                serde_json::from_str::<DataTypeAssertion>(
                    &serde_json::to_string(&assertion).unwrap()
                )
                .unwrap(),
                assertion
            );
        }
    }
    #[test]
    fn field_names_offsets_types_and_membership_keep_independent_slots() {
        let index = FieldIndex::new(0);
        let parts = [
            DataTypeAssertion::FieldPresence {
                index,
                presence: FieldPresence::Present,
            },
            DataTypeAssertion::FieldName {
                index,
                name: FieldName::new("next").unwrap(),
            },
            DataTypeAssertion::FieldType {
                index,
                type_id: TypeId::from_digest([1; 32]),
            },
            DataTypeAssertion::FieldOffset {
                index,
                bits: BitCount::new(3),
            },
            DataTypeAssertion::FieldSize {
                index,
                bits: BitCount::new(5),
            },
        ];
        let slots: std::collections::BTreeSet<_> = parts
            .iter()
            .map(DataTypeAssertion::fact_component)
            .collect();
        assert_eq!(slots.len(), 5);
        for part in parts {
            assert_eq!(
                serde_json::from_str::<DataTypeAssertion>(&serde_json::to_string(&part).unwrap())
                    .unwrap(),
                part
            );
            assert!(!part.contradicts(&part));
        }
        assert!(
            serde_json::from_str::<DataTypeAssertion>(
                r#"{"component":"field_size","index":0,"bits":"05"}"#
            )
            .is_err()
        );
        assert!(
            serde_json::from_str::<DataTypeAssertion>(
                r#"{"component":"size","bits":"8","extra":true}"#
            )
            .is_err()
        );
    }
}

#[cfg(test)]
mod definition_tests {
    use super::*;
    use proptest::prelude::*;
    #[test]
    fn definitions_and_recursive_references_round_trip_without_inlined_graphs() {
        let type_id = TypeId::from_digest([1; 32]);
        let parts = [
            DataTypeAssertion::Type { type_id },
            DataTypeAssertion::Shape {
                shape: TypeShape::Pointer { target: type_id },
            },
            DataTypeAssertion::Size {
                bits: BitCount::new(u64::MAX),
            },
            DataTypeAssertion::MinimumSize {
                bits: BitCount::new(0),
            },
            DataTypeAssertion::FieldMinimumSize {
                index: FieldIndex::new(u32::MAX),
                bits: BitCount::new(7),
            },
            DataTypeAssertion::Prototype {
                assertion: PrototypeAssertion::ReturnType {
                    index: precision_abi::ReturnIndex::new(0),
                    type_id,
                },
            },
        ];
        for part in parts {
            assert_eq!(
                serde_json::from_str::<DataTypeAssertion>(&serde_json::to_string(&part).unwrap())
                    .unwrap(),
                part
            );
            assert!(!part.contradicts(&part));
        }
    }
    proptest! {
        #[test]
        fn observed_widths_refute_exactly_smaller_widths_in_the_same_field(
            observed in any::<u64>(), declared in any::<u64>(), first in any::<u32>(), second in any::<u32>()
        ) {
            let observation = DataTypeAssertion::FieldMinimumSize {
                index: FieldIndex::new(first), bits: BitCount::new(observed) };
            let declaration = DataTypeAssertion::FieldSize {
                index: FieldIndex::new(second), bits: BitCount::new(declared) };
            prop_assert_eq!(observation.contradicts(&declaration), first == second && observed > declared);
            prop_assert_eq!(declaration.contradicts(&observation), first == second && observed > declared);
        }
    }
}
