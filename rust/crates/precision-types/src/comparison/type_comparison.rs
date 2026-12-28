use super::{TypeDefinition, TypeMismatch, TypeRelation};
use crate::{ArrayExtent, TypeId, TypeShape};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Type relation and the definition identities consulted to establish it.
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    Hash,
    Serialize,
    Deserialize,
    precision_wire_model_derive::WireModel,
)]
#[serde(deny_unknown_fields)]
#[wire(view = TypeComparisonView)]
pub struct TypeComparison {
    relation: TypeRelation,
    definitions: Vec<TypeId>,
}
impl TypeComparison {
    /// Compares semantic witnesses with checkpoints inside definition traversal.
    ///
    /// # Errors
    /// The original checkpoint refusal.
    pub fn compare_checked<E>(
        &self,
        other: &Self,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<std::cmp::Ordering, E> {
        checkpoint()?;
        let relation = self.relation.cmp(&other.relation);
        if relation != std::cmp::Ordering::Equal {
            return Ok(relation);
        }
        super::compare_type_id_slices::compare_type_id_slices(
            &self.definitions,
            &other.definitions,
            checkpoint,
        )
    }
    pub(super) fn from_checked(relation: TypeRelation, definitions: Vec<TypeId>) -> Self {
        Self {
            relation,
            definitions,
        }
    }

    /// Compares an ordered graph under caller-owned admission and checkpoints.
    ///
    /// The admission callback retains each requested element layout in its returned guard.
    /// The count callback preserves the caller's entry-count overflow refusal.
    ///
    /// # Errors
    /// Original admission or checkpoint refusal, invalid graph order or allocation failure.
    pub fn compare_scoped<E, G>(
        mut left: TypeId,
        mut right: TypeId,
        graph: &[(TypeId, TypeDefinition)],
        admit: &mut impl FnMut(usize, usize) -> Result<G, E>,
        increment: &mut impl FnMut(usize) -> Result<usize, E>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<super::ScopedTypeComparison<G>, super::CheckedTypeError<E>>
    where
        E: std::error::Error + 'static,
    {
        use super::checked_type_error::CheckedTypeError;
        use super::checked_type_set::CheckedTypeSet;
        super::checked_type_graph::validate(graph, checkpoint)?;
        let frame = admit(1, size_of::<super::ScopedTypeComparison<G>>())
            .map_err(CheckedTypeError::Stopped)?;
        let visited_frame = admit(1, size_of::<CheckedTypeSet<(TypeId, TypeId), G>>())
            .map_err(CheckedTypeError::Stopped)?;
        let mut definitions = CheckedTypeSet::new();
        let mut visited = CheckedTypeSet::new();
        let mut incomplete = false;
        let relation = loop {
            checkpoint().map_err(CheckedTypeError::Stopped)?;
            if left == right {
                break if incomplete {
                    TypeRelation::Unknown
                } else {
                    TypeRelation::Compatible
                };
            }
            if !visited.insert((left, right), admit, increment, checkpoint)? {
                break TypeRelation::Unknown;
            }
            let first = super::checked_type_graph::lookup(graph, left, checkpoint)?;
            let second = super::checked_type_graph::lookup(graph, right, checkpoint)?;
            if first.is_some() {
                definitions.insert(left, admit, increment, checkpoint)?;
            }
            if second.is_some() {
                definitions.insert(right, admit, increment, checkpoint)?;
            }
            if let (Some(left_bits), Some(right_bits)) = (
                first.and_then(|node| node.size()),
                second.and_then(|node| node.size()),
            ) && left_bits != right_bits
            {
                break TypeRelation::Incompatible {
                    mismatch: TypeMismatch::Width {
                        left,
                        right,
                        left_bits,
                        right_bits,
                    },
                };
            }
            if let Some(TypeShape::Alias { target }) = first.and_then(|node| node.shape()) {
                left = target;
                continue;
            }
            if let Some(TypeShape::Alias { target }) = second.and_then(|node| node.shape()) {
                right = target;
                continue;
            }
            let (Some(first), Some(second)) = (first, second) else {
                break TypeRelation::Unknown;
            };
            let (Some(left_shape), Some(right_shape)) = (first.shape(), second.shape()) else {
                break TypeRelation::Unknown;
            };
            match compare_shapes(left_shape, right_shape) {
                ShapeRelation::Compatible
                    if !incomplete && first.size().is_some() && second.size().is_some() =>
                {
                    break TypeRelation::Compatible;
                }
                ShapeRelation::Compatible | ShapeRelation::Unknown => break TypeRelation::Unknown,
                ShapeRelation::References(a, b) => {
                    if matches!(
                        left_shape,
                        TypeShape::Pointer { .. }
                            | TypeShape::MemberPointer { .. }
                            | TypeShape::Reference { .. }
                            | TypeShape::Array { .. }
                    ) && (first.size().is_none() || second.size().is_none())
                    {
                        incomplete = true;
                    }
                    left = a;
                    right = b;
                }
                ShapeRelation::Incompatible => {
                    break TypeRelation::Incompatible {
                        mismatch: TypeMismatch::Shape {
                            left,
                            right,
                            left_shape,
                            right_shape,
                        },
                    };
                }
            }
        };
        drop(visited);
        drop(visited_frame);
        let (definitions, backing) = definitions.into_parts();
        Ok(super::ScopedTypeComparison {
            comparison: TypeComparison::from_checked(relation, definitions),
            _backing: backing,
            _frame: frame,
        })
    }
    /// Iterative comparison over a finite resolved graph, preserving nominal uncertainty.
    #[must_use]
    pub fn compare(
        mut left: TypeId,
        mut right: TypeId,
        graph: &BTreeMap<TypeId, TypeDefinition>,
    ) -> Self {
        let mut definitions = BTreeSet::new();
        let mut visited = BTreeSet::new();
        let mut incomplete = false;
        let relation = loop {
            if left == right {
                break if incomplete {
                    TypeRelation::Unknown
                } else {
                    TypeRelation::Compatible
                };
            }
            if !visited.insert((left, right)) {
                break TypeRelation::Unknown;
            }
            let first = graph.get(&left);
            let second = graph.get(&right);
            if first.is_some() {
                definitions.insert(left);
            }
            if second.is_some() {
                definitions.insert(right);
            }
            if let (Some(left_bits), Some(right_bits)) = (
                first.and_then(|node| node.size()),
                second.and_then(|node| node.size()),
            ) && left_bits != right_bits
            {
                break TypeRelation::Incompatible {
                    mismatch: TypeMismatch::Width {
                        left,
                        right,
                        left_bits,
                        right_bits,
                    },
                };
            }
            if let Some(TypeShape::Alias { target }) = first.and_then(|node| node.shape()) {
                left = target;
                continue;
            }
            if let Some(TypeShape::Alias { target }) = second.and_then(|node| node.shape()) {
                right = target;
                continue;
            }
            let (Some(first), Some(second)) = (first, second) else {
                break TypeRelation::Unknown;
            };
            let (Some(left_shape), Some(right_shape)) = (first.shape(), second.shape()) else {
                break TypeRelation::Unknown;
            };
            match compare_shapes(left_shape, right_shape) {
                ShapeRelation::Compatible
                    if !incomplete && first.size().is_some() && second.size().is_some() =>
                {
                    break TypeRelation::Compatible;
                }
                ShapeRelation::Compatible | ShapeRelation::Unknown => break TypeRelation::Unknown,
                ShapeRelation::References(a, b) => {
                    if matches!(
                        left_shape,
                        TypeShape::Pointer { .. }
                            | TypeShape::MemberPointer { .. }
                            | TypeShape::Reference { .. }
                            | TypeShape::Array { .. }
                    ) && (first.size().is_none() || second.size().is_none())
                    {
                        incomplete = true;
                    }
                    left = a;
                    right = b;
                }
                ShapeRelation::Incompatible => {
                    break TypeRelation::Incompatible {
                        mismatch: TypeMismatch::Shape {
                            left,
                            right,
                            left_shape,
                            right_shape,
                        },
                    };
                }
            }
        };
        Self {
            relation,
            definitions: definitions.into_iter().collect(),
        }
    }
    /// Established relation or explicit uncertainty.
    #[must_use]
    pub const fn relation(&self) -> &TypeRelation {
        &self.relation
    }
    /// Consulted definitions in stable identity order.
    #[must_use]
    pub fn definitions(&self) -> &[TypeId] {
        &self.definitions
    }
}

impl PartialOrd for TypeComparison {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for TypeComparison {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        match self.compare_checked(other, &mut || Ok::<_, std::convert::Infallible>(())) {
            Ok(ordering) => ordering,
            Err(never) => match never {},
        }
    }
}

// One referenced child per currently represented non-nominal shape.
enum ShapeRelation {
    Compatible,
    References(TypeId, TypeId),
    Incompatible,
    Unknown,
}
fn compare_shapes(left: TypeShape, right: TypeShape) -> ShapeRelation {
    match (left, right) {
        (TypeShape::Primitive { encoding: first }, TypeShape::Primitive { encoding: second }) => {
            if first == second {
                ShapeRelation::Compatible
            } else if matches!(first, crate::PrimitiveEncoding::Character)
                || matches!(second, crate::PrimitiveEncoding::Character)
            {
                ShapeRelation::Unknown
            } else {
                ShapeRelation::Incompatible
            }
        }
        (TypeShape::Pointer { target: first }, TypeShape::Pointer { target: second }) => {
            ShapeRelation::References(first, second)
        }
        (
            TypeShape::MemberPointer {
                containing_type: first_class,
                target: first,
            },
            TypeShape::MemberPointer {
                containing_type: second_class,
                target: second,
            },
        ) => {
            if first_class == second_class {
                ShapeRelation::References(first, second)
            } else {
                ShapeRelation::Unknown
            }
        }
        (
            TypeShape::Reference {
                target: first,
                category: a,
            },
            TypeShape::Reference {
                target: second,
                category: b,
            },
        ) if a == b => ShapeRelation::References(first, second),
        (
            TypeShape::Qualified {
                target: first,
                qualifier: a,
            },
            TypeShape::Qualified {
                target: second,
                qualifier: b,
            },
        ) if a == b => ShapeRelation::References(first, second),
        (
            TypeShape::Array {
                element: first,
                extent: a,
            },
            TypeShape::Array {
                element: second,
                extent: b,
            },
        ) => match (a, b) {
            (ArrayExtent::Known { count: a }, ArrayExtent::Known { count: b }) if a != b => {
                ShapeRelation::Incompatible
            }
            (ArrayExtent::Known { .. }, ArrayExtent::Known { .. }) => {
                ShapeRelation::References(first, second)
            }
            _ => ShapeRelation::Unknown,
        },
        (TypeShape::Qualified { .. }, TypeShape::Qualified { .. })
        | (TypeShape::Record { .. }, TypeShape::Record { .. })
        | (TypeShape::Enumeration { .. }, TypeShape::Enumeration { .. })
        | (TypeShape::Function {}, TypeShape::Function {})
        | (TypeShape::Alias { .. }, _)
        | (_, TypeShape::Alias { .. }) => ShapeRelation::Unknown,
        _ => ShapeRelation::Incompatible,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PrimitiveEncoding, Qualifier, RecordKind};
    use precision_binary_model::{BitCount, ElementCount};
    use proptest::prelude::*;

    fn identity(index: u64) -> TypeId {
        let mut bytes = [0; 32];
        bytes[..8].copy_from_slice(&index.to_le_bytes());
        TypeId::from_digest(bytes)
    }
    fn primitive(bits: u64, encoding: PrimitiveEncoding) -> TypeDefinition {
        TypeDefinition::builder()
            .shape(TypeShape::Primitive { encoding })
            .size(BitCount::new(bits))
            .build()
    }

    #[test]
    fn checked_witness_order_matches_fields_and_stops_inside_definitions() {
        let witnesses = [
            TypeComparison {
                relation: TypeRelation::Compatible,
                definitions: vec![identity(1), identity(2)],
            },
            TypeComparison {
                relation: TypeRelation::Compatible,
                definitions: vec![identity(1), identity(3)],
            },
            TypeComparison {
                relation: TypeRelation::Unknown,
                definitions: vec![],
            },
        ];
        for left in &witnesses {
            for right in &witnesses {
                let expected =
                    (&left.relation, &left.definitions).cmp(&(&right.relation, &right.definitions));
                assert_eq!(left.cmp(right), expected);
                assert_eq!(
                    left.compare_checked(right, &mut || Ok::<_, usize>(()))
                        .unwrap(),
                    expected
                );
            }
        }
        let mut checks = 0;
        witnesses[0]
            .compare_checked(&witnesses[1], &mut || {
                checks += 1;
                Ok::<_, usize>(())
            })
            .unwrap();
        for stop_at in 1..=checks {
            let mut reached = 0;
            let stopped = witnesses[0].compare_checked(&witnesses[1], &mut || {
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

    struct Guard {
        live: std::rc::Rc<std::cell::Cell<usize>>,
        bytes: usize,
    }
    impl Drop for Guard {
        fn drop(&mut self) {
            self.live.set(self.live.get() - self.bytes);
        }
    }

    #[test]
    fn scoped_comparison_preserves_graph_semantics_and_every_original_stop() {
        use std::{cell::Cell, rc::Rc};
        #[derive(Debug, thiserror::Error)]
        enum Stop {
            #[error("checkpoint stopped")]
            Checkpoint,
            #[error("entry count overflow")]
            Count,
        }
        let a = identity(1);
        let b = identity(2);
        let c = identity(3);
        let graphs = [
            BTreeMap::new(),
            BTreeMap::from([
                (a, primitive(32, PrimitiveEncoding::SignedInteger)),
                (b, primitive(64, PrimitiveEncoding::SignedInteger)),
            ]),
            BTreeMap::from([
                (
                    a,
                    TypeDefinition::builder()
                        .shape(TypeShape::Alias { target: c })
                        .build(),
                ),
                (b, primitive(32, PrimitiveEncoding::Float)),
                (c, primitive(32, PrimitiveEncoding::SignedInteger)),
            ]),
            BTreeMap::from([
                (
                    a,
                    TypeDefinition::builder()
                        .shape(TypeShape::Alias { target: b })
                        .build(),
                ),
                (
                    b,
                    TypeDefinition::builder()
                        .shape(TypeShape::Alias { target: a })
                        .build(),
                ),
            ]),
        ];
        for graph in graphs {
            let ordered: Vec<_> = graph
                .iter()
                .map(|(id, definition)| (*id, *definition))
                .collect();
            let expected = TypeComparison::compare(a, b, &graph);
            let live = Rc::new(Cell::new(7));
            let mut admit = |count: usize, size: usize| {
                let bytes = count.checked_mul(size).ok_or(Stop::Count)?;
                live.set(live.get() + bytes);
                Ok(Guard {
                    live: Rc::clone(&live),
                    bytes,
                })
            };
            let mut increment = |count: usize| count.checked_add(1).ok_or(Stop::Count);
            let mut checks = 0;
            let scoped = TypeComparison::compare_scoped(
                a,
                b,
                &ordered,
                &mut admit,
                &mut increment,
                &mut || {
                    checks += 1;
                    Ok::<_, Stop>(())
                },
            )
            .unwrap();
            assert_eq!(scoped.comparison(), &expected);
            drop(scoped);
            assert_eq!(live.get(), 7);
            for stop_at in 1..=checks {
                let mut reached = 0;
                let stopped = TypeComparison::compare_scoped(
                    a,
                    b,
                    &ordered,
                    &mut admit,
                    &mut increment,
                    &mut || {
                        reached += 1;
                        if reached == stop_at {
                            Err(Stop::Checkpoint)
                        } else {
                            Ok(())
                        }
                    },
                );
                assert!(matches!(
                    stopped,
                    Err(crate::CheckedTypeError::Stopped(Stop::Checkpoint))
                ));
                assert_eq!(live.get(), 7);
            }
        }
    }

    #[test]
    fn scoped_comparison_refuses_unordered_graph_before_admission() {
        #[derive(Debug, thiserror::Error)]
        #[error("stopped")]
        struct Stop;
        let first = identity(1);
        let second = identity(2);
        let ordered = BTreeMap::from([
            (first, primitive(32, PrimitiveEncoding::SignedInteger)),
            (second, primitive(64, PrimitiveEncoding::SignedInteger)),
        ]);
        let mut graph: Vec<_> = ordered.into_iter().collect();
        graph.reverse();
        let mut admissions = 0;
        let result = TypeComparison::compare_scoped(
            first,
            second,
            &graph,
            &mut |_, _| {
                admissions += 1;
                Ok::<_, Stop>(())
            },
            &mut |count| Ok::<_, Stop>(count + 1),
            &mut || Ok::<_, Stop>(()),
        );
        assert!(matches!(
            result,
            Err(crate::CheckedTypeError::GraphNotOrdered { index: 1 })
        ));
        assert_eq!(admissions, 0);
    }

    #[test]
    fn scoped_comparison_preserves_admission_refusal() {
        #[derive(Debug, thiserror::Error)]
        #[error("admission stopped")]
        struct Stop;
        let result = TypeComparison::compare_scoped(
            identity(1),
            identity(2),
            &[],
            &mut |_, _| Err::<(), _>(Stop),
            &mut |count| Ok::<_, Stop>(count + 1),
            &mut || Ok::<_, Stop>(()),
        );
        assert!(matches!(
            result,
            Err(crate::CheckedTypeError::Stopped(Stop))
        ));
    }

    #[test]
    fn inline_mismatch_preserves_the_boxed_serialized_shape() {
        let left = identity(1);
        let right = identity(2);
        for mismatch in [
            TypeMismatch::Width {
                left,
                right,
                left_bits: BitCount::new(32),
                right_bits: BitCount::new(64),
            },
            TypeMismatch::Shape {
                left,
                right,
                left_shape: TypeShape::Primitive {
                    encoding: PrimitiveEncoding::SignedInteger,
                },
                right_shape: TypeShape::Primitive {
                    encoding: PrimitiveEncoding::Float,
                },
            },
        ] {
            let boxed = serde_json::to_value(Box::new(mismatch.clone())).unwrap();
            let relation = TypeRelation::Incompatible { mismatch };
            assert_eq!(
                serde_json::to_value(&relation).unwrap(),
                serde_json::json!({ "relation": "incompatible", "mismatch": boxed }),
            );
            assert_eq!(
                serde_json::from_value::<TypeRelation>(serde_json::to_value(&relation).unwrap())
                    .unwrap(),
                relation
            );
        }
    }
    #[test]
    fn identity_missing_and_nominal_definitions_stay_distinct() {
        let a = identity(1);
        let b = identity(2);
        assert_eq!(
            TypeComparison::compare(a, a, &BTreeMap::new()).relation(),
            &TypeRelation::Compatible
        );
        assert_eq!(
            TypeComparison::compare(a, b, &BTreeMap::new()).relation(),
            &TypeRelation::Unknown
        );
        for shape in [
            TypeShape::Record {
                category: RecordKind::Structure,
            },
            TypeShape::Enumeration { underlying: None },
            TypeShape::Function {},
        ] {
            let graph = BTreeMap::from([
                (
                    a,
                    TypeDefinition::builder()
                        .shape(shape)
                        .size(BitCount::new(32))
                        .build(),
                ),
                (
                    b,
                    TypeDefinition::builder()
                        .shape(shape)
                        .size(BitCount::new(32))
                        .build(),
                ),
            ]);
            assert_eq!(
                TypeComparison::compare(a, b, &graph).relation(),
                &TypeRelation::Unknown
            );
        }
    }
    #[test]
    fn exact_widths_and_encodings_supply_typed_witnesses() {
        let a = identity(1);
        let b = identity(2);
        let signed = PrimitiveEncoding::SignedInteger;
        let graph = BTreeMap::from([(a, primitive(32, signed)), (b, primitive(64, signed))]);
        let comparison = TypeComparison::compare(a, b, &graph);
        assert!(
            matches!(comparison.relation(), TypeRelation::Incompatible { mismatch }
                if matches!(mismatch, TypeMismatch::Width {left_bits,right_bits,..}
                    if left_bits.get()==32 && right_bits.get()==64))
        );
        assert_eq!(comparison.definitions(), [a, b]);
        let graph = BTreeMap::from([
            (a, primitive(32, signed)),
            (b, primitive(32, PrimitiveEncoding::Float)),
        ]);
        assert!(matches!(
            TypeComparison::compare(a, b, &graph).relation(),
            TypeRelation::Incompatible { mismatch }
                if matches!(mismatch, TypeMismatch::Shape { .. })
        ));
        let graph = BTreeMap::from([(a, primitive(32, signed)), (b, primitive(32, signed))]);
        assert_eq!(
            TypeComparison::compare(a, b, &graph).relation(),
            &TypeRelation::Compatible
        );
    }
    #[test]
    fn alias_chains_and_cycles_do_not_recurse_or_invent_relations() {
        let mut graph = BTreeMap::new();
        for index in 1..10_000 {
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
            identity(10_000),
            primitive(32, PrimitiveEncoding::SignedInteger),
        );
        graph.insert(
            identity(10_001),
            primitive(32, PrimitiveEncoding::SignedInteger),
        );
        assert_eq!(
            TypeComparison::compare(identity(1), identity(10_001), &graph).relation(),
            &TypeRelation::Compatible
        );
        graph.insert(
            identity(10_000),
            TypeDefinition::builder()
                .shape(TypeShape::Alias {
                    target: identity(1),
                })
                .build(),
        );
        assert_eq!(
            TypeComparison::compare(identity(1), identity(10_001), &graph).relation(),
            &TypeRelation::Unknown
        );
    }
    #[test]
    fn pointer_cycles_and_incomplete_widths_remain_uncertain() {
        let a = identity(1);
        let b = identity(2);
        let target = identity(3);
        let graph = BTreeMap::from([
            (
                a,
                TypeDefinition::builder()
                    .shape(TypeShape::Pointer { target: a })
                    .size(BitCount::new(32))
                    .build(),
            ),
            (
                b,
                TypeDefinition::builder()
                    .shape(TypeShape::Pointer { target: b })
                    .size(BitCount::new(32))
                    .build(),
            ),
        ]);
        assert_eq!(
            TypeComparison::compare(a, b, &graph).relation(),
            &TypeRelation::Unknown
        );
        let graph = BTreeMap::from([
            (
                a,
                TypeDefinition::builder()
                    .shape(TypeShape::Pointer { target })
                    .build(),
            ),
            (
                b,
                TypeDefinition::builder()
                    .shape(TypeShape::Pointer { target })
                    .size(BitCount::new(32))
                    .build(),
            ),
        ]);
        assert_eq!(
            TypeComparison::compare(a, b, &graph).relation(),
            &TypeRelation::Unknown
        );
    }
    #[test]
    fn arrays_keep_unknown_zero_and_known_extents_separate() {
        let a = identity(1);
        let b = identity(2);
        let target = identity(3);
        let definition = |extent| {
            TypeDefinition::builder()
                .shape(TypeShape::Array {
                    element: target,
                    extent,
                })
                .size(BitCount::new(0))
                .build()
        };
        let known = |count| ArrayExtent::Known {
            count: ElementCount::new(count),
        };
        for (extent, expected) in [
            (ArrayExtent::Unknown {}, TypeRelation::Unknown),
            (known(0), TypeRelation::Compatible),
        ] {
            let graph = BTreeMap::from([(a, definition(known(0))), (b, definition(extent))]);
            assert_eq!(TypeComparison::compare(a, b, &graph).relation(), &expected);
        }
        let graph = BTreeMap::from([(a, definition(known(0))), (b, definition(known(1)))]);
        assert!(matches!(
            TypeComparison::compare(a, b, &graph).relation(),
            TypeRelation::Incompatible { .. }
        ));
    }
    #[test]
    fn differing_qualifiers_do_not_assume_a_conversion_rule() {
        let a = identity(1);
        let b = identity(2);
        let target = identity(3);
        let definition = |qualifier| {
            TypeDefinition::builder()
                .shape(TypeShape::Qualified { target, qualifier })
                .build()
        };
        let graph = BTreeMap::from([
            (a, definition(Qualifier::Const)),
            (b, definition(Qualifier::Volatile)),
        ]);
        assert_eq!(
            TypeComparison::compare(a, b, &graph).relation(),
            &TypeRelation::Unknown
        );
    }
    proptest! {
        #[test]
        fn width_incompatibility_is_symmetric_and_uses_full_domain(first in any::<u64>(),second in any::<u64>()) {
            let a=identity(1); let b=identity(2);
            let graph=BTreeMap::from([(a,primitive(first,PrimitiveEncoding::UnsignedInteger)),(b,primitive(second,PrimitiveEncoding::UnsignedInteger))]);
            for (left,right) in [(a,b),(b,a)] {
                let comparison=TypeComparison::compare(left,right,&graph);
                prop_assert_eq!(matches!(comparison.relation(),TypeRelation::Incompatible {..}),first!=second);
                prop_assert_eq!(matches!(comparison.relation(),TypeRelation::Compatible),first==second);
            }
        }
    }
}
