use super::{IntegerRangeViolation, TypeDefinition};
use crate::{IntegerValue, PrimitiveEncoding, TypeId, TypeShape};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Integer range contradiction, when provable, and its consulted definitions.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IntegerTypeCheck {
    value: IntegerValue,
    declared_type: TypeId,
    violation: Option<IntegerRangeViolation>,
    definitions: Vec<TypeId>,
}
impl IntegerTypeCheck {
    /// Borrows the immutable wire representation.
    #[must_use]
    pub fn wire_view(&self) -> super::IntegerTypeCheckView<'_> {
        super::IntegerTypeCheckView::new(self)
    }

    fn projection(&self) -> super::integer_type_check_projection::IntegerTypeCheckProjection<'_> {
        super::integer_type_check_projection::IntegerTypeCheckProjection {
            value: &self.value,
            declared_type: self.declared_type,
            violation: self.violation.as_ref(),
            definitions: &self.definitions,
        }
    }
    /// Compares range witnesses with checkpoints inside variable values and definitions.
    ///
    /// # Errors
    /// The original checkpoint refusal.
    pub fn compare_checked<E>(
        &self,
        other: &Self,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<std::cmp::Ordering, E> {
        self.projection()
            .compare_checked(&other.projection(), checkpoint)
    }
    /// Checks an integer against an admitted ordered graph under the original checkpoint.
    ///
    /// # Errors
    /// Original graph, admission, checkpoint or allocation refusal.
    pub fn check_scoped<E, G>(
        value: &IntegerValue,
        mut type_id: TypeId,
        graph: &[(TypeId, TypeDefinition)],
        admit: &mut impl FnMut(usize, usize) -> Result<G, E>,
        increment: &mut impl FnMut(usize) -> Result<usize, E>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<super::ScopedIntegerTypeCheck<G>, super::CheckedIntegerTypeError<E>>
    where
        E: std::error::Error + 'static,
    {
        use super::{CheckedIntegerTypeError, CheckedTypeError};
        super::checked_type_graph::validate(graph, checkpoint)
            .map_err(CheckedIntegerTypeError::Graph)?;
        let frame_bytes = size_of::<super::ScopedIntegerTypeCheck<G>>()
            - size_of::<crate::ScopedIntegerValue<G>>();
        let frame = admit(1, frame_bytes)
            .map_err(CheckedTypeError::Stopped)
            .map_err(CheckedIntegerTypeError::Graph)?;
        let set_frame = admit(
            1,
            size_of::<super::checked_type_set::CheckedTypeSet<TypeId, G>>(),
        )
        .map_err(CheckedTypeError::Stopped)
        .map_err(CheckedIntegerTypeError::Graph)?;
        let declared_type = type_id;
        let mut definitions = super::checked_type_set::CheckedTypeSet::new();
        let violation = loop {
            checkpoint()
                .map_err(CheckedTypeError::Stopped)
                .map_err(CheckedIntegerTypeError::Graph)?;
            if !definitions
                .insert(type_id, admit, increment, checkpoint)
                .map_err(CheckedIntegerTypeError::Graph)?
            {
                break None;
            }
            let Some(definition) = super::checked_type_graph::lookup(graph, type_id, checkpoint)
                .map_err(CheckedIntegerTypeError::Graph)?
            else {
                break None;
            };
            match definition.shape() {
                Some(
                    TypeShape::Alias { target }
                    | TypeShape::Qualified { target, .. }
                    | TypeShape::Enumeration {
                        underlying: Some(target),
                    },
                ) => type_id = target,
                Some(TypeShape::Primitive { encoding }) => {
                    break primitive_violation(value, type_id, encoding, definition.size());
                }
                _ => break None,
            }
        };
        let value = value
            .copy_checked(admit, checkpoint)
            .map_err(CheckedIntegerTypeError::Integer)?;
        let (definitions, backing) = definitions.into_parts();
        drop(set_frame);
        Ok(super::ScopedIntegerTypeCheck {
            value,
            declared_type,
            violation,
            definitions,
            _backing: backing,
            _frame: frame,
        })
    }

    /// Follows transparent definitions without treating unknown value semantics as a contradiction.
    #[must_use]
    pub fn check(
        value: &IntegerValue,
        mut type_id: TypeId,
        graph: &BTreeMap<TypeId, TypeDefinition>,
    ) -> Self {
        let declared_type = type_id;
        let mut definitions = BTreeSet::new();
        let violation = loop {
            if !definitions.insert(type_id) {
                break None;
            }
            let Some(definition) = graph.get(&type_id) else {
                break None;
            };
            match definition.shape() {
                Some(
                    TypeShape::Alias { target }
                    | TypeShape::Qualified { target, .. }
                    | TypeShape::Enumeration {
                        underlying: Some(target),
                    },
                ) => type_id = target,
                Some(TypeShape::Primitive { encoding }) => {
                    break primitive_violation(value, type_id, encoding, definition.size());
                }
                _ => break None,
            }
        };
        Self {
            value: value.clone(),
            declared_type,
            violation,
            definitions: definitions.into_iter().collect(),
        }
    }
    /// Exact observed semantic value.
    #[must_use]
    pub const fn value(&self) -> &IntegerValue {
        &self.value
    }
    /// Declared type before transparent definition traversal.
    #[must_use]
    pub const fn declared_type(&self) -> TypeId {
        self.declared_type
    }
    /// A typed contradiction; absence includes both compatible values and unavailable semantics.
    #[must_use]
    pub const fn violation(&self) -> Option<&IntegerRangeViolation> {
        self.violation.as_ref()
    }
    /// Consulted identities in stable order, including an unavailable definition.
    #[must_use]
    pub fn definitions(&self) -> &[TypeId] {
        &self.definitions
    }
}

impl precision_wire_model::WireValue for IntegerTypeCheck {
    fn visit_root(
        &self,
        visitor: &mut precision_wire_model::NodeVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        precision_wire_model::WireValue::visit_root(&self.projection(), visitor)
    }
}

impl precision_wire_model::WireObject for IntegerTypeCheck {
    fn visit_members(
        &self,
        visitor: &mut precision_wire_model::MemberVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        precision_wire_model::WireObject::visit_members(&self.projection(), visitor)
    }
}

impl PartialOrd for IntegerTypeCheck {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for IntegerTypeCheck {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        match self.compare_checked(other, &mut || Ok::<_, std::convert::Infallible>(())) {
            Ok(ordering) => ordering,
            Err(never) => match never {},
        }
    }
}

fn primitive_violation(
    value: &IntegerValue,
    type_id: TypeId,
    encoding: PrimitiveEncoding,
    bits: Option<precision_binary_model::BitCount>,
) -> Option<IntegerRangeViolation> {
    match encoding {
        PrimitiveEncoding::Boolean if !value.fits_boolean() => {
            Some(IntegerRangeViolation::Boolean { type_id })
        }
        PrimitiveEncoding::SignedInteger | PrimitiveEncoding::SignedCharacter => bits
            .filter(|bits| !value.fits_signed(*bits))
            .map(|bits| IntegerRangeViolation::Signed { type_id, bits }),
        PrimitiveEncoding::UnsignedInteger | PrimitiveEncoding::UnsignedCharacter => bits
            .filter(|bits| !value.fits_unsigned(*bits))
            .map(|bits| IntegerRangeViolation::Unsigned { type_id, bits }),
        PrimitiveEncoding::Void
        | PrimitiveEncoding::Boolean
        | PrimitiveEncoding::Float
        | PrimitiveEncoding::ComplexFloat
        | PrimitiveEncoding::Character => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Qualifier;
    use precision_binary_model::BitCount;

    fn identity(index: u32) -> TypeId {
        let mut bytes = [0; 32];
        bytes[..4].copy_from_slice(&index.to_be_bytes());
        TypeId::from_digest(bytes)
    }
    fn integer(value: i128) -> IntegerValue {
        IntegerValue::from_signed_bytes_be(&value.to_be_bytes())
    }
    fn primitive(encoding: PrimitiveEncoding, bits: Option<u64>) -> TypeDefinition {
        TypeDefinition::builder()
            .shape(TypeShape::Primitive { encoding })
            .maybe_size(bits.map(BitCount::new))
            .build()
    }

    #[test]
    fn checked_range_witness_order_matches_fields_and_stops_inside_values() {
        let large = IntegerValue::from_signed_bytes_be(&[1; 32]);
        let witnesses = [
            IntegerTypeCheck {
                value: integer(-1),
                declared_type: identity(1),
                violation: None,
                definitions: vec![identity(1)],
            },
            IntegerTypeCheck {
                value: large.clone(),
                declared_type: identity(1),
                violation: None,
                definitions: vec![identity(1), identity(2)],
            },
            IntegerTypeCheck {
                value: large,
                declared_type: identity(1),
                violation: None,
                definitions: vec![identity(1), identity(3)],
            },
        ];
        for left in &witnesses {
            for right in &witnesses {
                let expected = (
                    &left.value,
                    left.declared_type,
                    &left.violation,
                    &left.definitions,
                )
                    .cmp(&(
                        &right.value,
                        right.declared_type,
                        &right.violation,
                        &right.definitions,
                    ));
                assert_eq!(left.cmp(right), expected);
                assert_eq!(
                    left.compare_checked(right, &mut || Ok::<_, usize>(()))
                        .unwrap(),
                    expected
                );
            }
        }
        let mut checks = 0;
        witnesses[1]
            .compare_checked(&witnesses[2], &mut || {
                checks += 1;
                Ok::<_, usize>(())
            })
            .unwrap();
        for stop_at in 1..=checks {
            let mut reached = 0;
            let stopped = witnesses[1].compare_checked(&witnesses[2], &mut || {
                reached += 1;
                if reached == stop_at {
                    Err(stop_at)
                } else {
                    Ok(())
                }
            });
            assert_eq!(stopped, Err(stop_at));
        }
    }
    #[test]
    fn checked_integer_type_retains_value_and_matches_graph_result() {
        use std::cell::Cell;
        use std::rc::Rc;

        #[derive(Debug, thiserror::Error)]
        #[error("checkpoint stopped")]
        struct Stop;
        #[derive(Debug)]
        struct Grant(Rc<Cell<usize>>);
        impl Drop for Grant {
            fn drop(&mut self) {
                self.0.set(self.0.get() - 1);
            }
        }
        let first = identity(1);
        let second = identity(2);
        let graph = [
            (
                first,
                TypeDefinition::builder()
                    .shape(TypeShape::Alias { target: second })
                    .build(),
            ),
            (second, primitive(PrimitiveEncoding::SignedInteger, Some(8))),
        ];
        let value = integer(128);
        let expected = IntegerTypeCheck::check(&value, first, &BTreeMap::from(graph));
        let live = Rc::new(Cell::new(0));
        let mut admit = |_, _| {
            live.set(live.get() + 1);
            Ok::<_, Stop>(Grant(live.clone()))
        };
        let mut checks = 0;
        let actual = IntegerTypeCheck::check_scoped(
            &value,
            first,
            &graph,
            &mut admit,
            &mut |count| Ok(count + 1),
            &mut || {
                checks += 1;
                Ok::<_, Stop>(())
            },
        )
        .unwrap();
        assert_eq!(actual.value(), expected.value());
        assert_eq!(actual.declared_type(), expected.declared_type());
        assert_eq!(actual.violation(), expected.violation());
        assert_eq!(actual.definitions(), expected.definitions());
        assert!(live.get() > 0);
        drop(actual);
        assert_eq!(live.get(), 0);
        for stop_at in 1..=checks {
            let mut reached = 0;
            let stopped = IntegerTypeCheck::check_scoped(
                &value,
                first,
                &graph,
                &mut admit,
                &mut |count| Ok(count + 1),
                &mut || {
                    reached += 1;
                    if reached == stop_at {
                        Err(Stop)
                    } else {
                        Ok(())
                    }
                },
            );
            assert!(matches!(
                stopped,
                Err(super::super::CheckedIntegerTypeError::Graph(
                    super::super::CheckedTypeError::Stopped(Stop)
                ) | super::super::CheckedIntegerTypeError::Integer(
                    crate::CheckedIntegerError::Stopped(Stop)
                ))
            ));
            assert_eq!(live.get(), 0);
        }
    }
    #[test]
    fn ranges_require_known_integer_semantics_and_preserve_typed_causes() {
        let type_id = identity(1);
        for encoding in [
            PrimitiveEncoding::SignedInteger,
            PrimitiveEncoding::SignedCharacter,
        ] {
            let graph = BTreeMap::from([(type_id, primitive(encoding, Some(8)))]);
            for value in [-128, 0, 127] {
                assert!(
                    IntegerTypeCheck::check(&integer(value), type_id, &graph)
                        .violation()
                        .is_none()
                );
            }
            assert_eq!(
                IntegerTypeCheck::check(&integer(128), type_id, &graph).violation(),
                Some(&IntegerRangeViolation::Signed {
                    type_id,
                    bits: BitCount::new(8)
                })
            );
        }
        for encoding in [
            PrimitiveEncoding::UnsignedInteger,
            PrimitiveEncoding::UnsignedCharacter,
        ] {
            let graph = BTreeMap::from([(type_id, primitive(encoding, Some(8)))]);
            for value in [0, 255] {
                assert!(
                    IntegerTypeCheck::check(&integer(value), type_id, &graph)
                        .violation()
                        .is_none()
                );
            }
            for value in [-1, 256] {
                assert_eq!(
                    IntegerTypeCheck::check(&integer(value), type_id, &graph).violation(),
                    Some(&IntegerRangeViolation::Unsigned {
                        type_id,
                        bits: BitCount::new(8)
                    })
                );
            }
        }
        let graph = BTreeMap::from([(type_id, primitive(PrimitiveEncoding::Boolean, None))]);
        for value in [0, 1] {
            assert!(
                IntegerTypeCheck::check(&integer(value), type_id, &graph)
                    .violation()
                    .is_none()
            );
        }
        assert_eq!(
            IntegerTypeCheck::check(&integer(2), type_id, &graph).violation(),
            Some(&IntegerRangeViolation::Boolean { type_id })
        );
        for encoding in [
            PrimitiveEncoding::Void,
            PrimitiveEncoding::Character,
            PrimitiveEncoding::Float,
            PrimitiveEncoding::ComplexFloat,
            PrimitiveEncoding::SignedInteger,
            PrimitiveEncoding::UnsignedInteger,
        ] {
            let graph = BTreeMap::from([(type_id, primitive(encoding, None))]);
            assert!(
                IntegerTypeCheck::check(&integer(-1000), type_id, &graph)
                    .violation()
                    .is_none()
            );
        }
    }
    #[test]
    fn aliases_qualifiers_and_enum_underlying_types_retain_the_full_trace() {
        let (alias, qualified, enumeration, scalar) =
            (identity(1), identity(2), identity(3), identity(4));
        let graph = BTreeMap::from([
            (
                alias,
                TypeDefinition::builder()
                    .shape(TypeShape::Alias { target: qualified })
                    .build(),
            ),
            (
                qualified,
                TypeDefinition::builder()
                    .shape(TypeShape::Qualified {
                        target: enumeration,
                        qualifier: Qualifier::Const,
                    })
                    .build(),
            ),
            (
                enumeration,
                TypeDefinition::builder()
                    .shape(TypeShape::Enumeration {
                        underlying: Some(scalar),
                    })
                    .build(),
            ),
            (
                scalar,
                primitive(PrimitiveEncoding::UnsignedInteger, Some(8)),
            ),
        ]);
        let checked = IntegerTypeCheck::check(&integer(-1), alias, &graph);
        assert_eq!(checked.value(), &integer(-1));
        assert_eq!(checked.declared_type(), alias);
        assert_eq!(
            checked.definitions(),
            &[alias, qualified, enumeration, scalar]
        );
        assert_eq!(
            checked.violation(),
            Some(&IntegerRangeViolation::Unsigned {
                type_id: scalar,
                bits: BitCount::new(8)
            })
        );
        assert!(
            serde_json::to_string(&checked)
                .unwrap()
                .contains("unsigned")
        );
    }
    #[test]
    fn cycles_missing_definitions_and_nonvalue_shapes_never_invent_a_range() {
        let type_id = identity(1);
        for shape in [
            TypeShape::Alias { target: type_id },
            TypeShape::Pointer { target: type_id },
            TypeShape::Enumeration { underlying: None },
            TypeShape::Function {},
        ] {
            let graph = BTreeMap::from([(
                type_id,
                TypeDefinition::builder()
                    .shape(shape)
                    .size(BitCount::new(1))
                    .build(),
            )]);
            assert!(
                IntegerTypeCheck::check(&integer(9999), type_id, &graph)
                    .violation()
                    .is_none()
            );
        }
        let checked = IntegerTypeCheck::check(&integer(-1), type_id, &BTreeMap::new());
        assert!(checked.violation().is_none());
        assert_eq!(checked.definitions(), &[type_id]);
    }
    #[test]
    fn long_definition_chains_and_extreme_widths_are_iterative() {
        let mut graph = BTreeMap::new();
        for index in 0..10000 {
            graph.insert(
                identity(index),
                TypeDefinition::builder()
                    .shape(TypeShape::Alias {
                        target: identity(index + 1),
                    })
                    .build(),
            );
        }
        graph.insert(
            identity(10000),
            primitive(PrimitiveEncoding::SignedInteger, Some(u64::MAX)),
        );
        let checked = IntegerTypeCheck::check(&integer(i128::MIN), identity(0), &graph);
        assert!(checked.violation().is_none());
        assert_eq!(checked.definitions().len(), 10001);
        graph.insert(
            identity(10000),
            primitive(PrimitiveEncoding::UnsignedInteger, Some(u64::MAX)),
        );
        assert!(
            IntegerTypeCheck::check(&integer(-1), identity(0), &graph)
                .violation()
                .is_some()
        );
    }
}
