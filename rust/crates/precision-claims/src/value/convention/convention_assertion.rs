use crate::FactComponent;
use precision_abi::{CallingConventionName, ParameterIndex, ReturnIndex, ValueStorage};
use precision_binary_model::ByteCount;
use precision_wire_model_derive::WireSource;
use serde::{Deserialize, Serialize};

use super::ConventionAssertionScope;

/// Independently arbitrated calling-convention assertion at a function entry.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, WireSource)]
#[serde(tag = "component", rename_all = "snake_case", deny_unknown_fields)]
#[wire_source(error = ConventionAssertionSourceError, constructed, borrowed, buffered_error = ConventionAssertionBufferedSourceError)]
pub enum ConventionAssertion {
    /// Descriptive convention label, without implicit storage assignments.
    Label {
        /// Extensible label.
        name: CallingConventionName,
    },
    /// Actual location of one parameter.
    ParameterLocation {
        /// Zero-based parameter identity.
        index: ParameterIndex,
        /// Known bits and their physical locations.
        storage: ValueStorage,
    },
    /// Actual location of one output.
    ReturnLocation {
        /// Zero-based output identity.
        index: ReturnIndex,
        /// Known bits and their physical locations.
        storage: ValueStorage,
    },
    /// Bytes removed by the callee beyond its return address.
    StackCleanup {
        /// Callee argument cleanup; zero is meaningful.
        bytes: ByteCount,
    },
}
impl ConventionAssertion {
    /// Borrows the immutable wire representation.
    #[must_use]
    pub fn wire_view(&self) -> super::ConventionAssertionView<'_> {
        super::ConventionAssertionView::new(self)
    }

    /// Compares assertions with checkpoints inside names and storage pieces.
    ///
    /// # Errors
    /// The first checkpoint refusal.
    pub fn compare_checked<E>(
        &self,
        other: &Self,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<std::cmp::Ordering, E> {
        super::ConventionAssertionBorrowed::from(self)
            .compare_checked(super::ConventionAssertionBorrowed::from(other), checkpoint)
    }

    /// Tests contradictory evidence with checkpoints inside names and storage pieces.
    ///
    /// # Errors
    /// The first checkpoint refusal.
    pub fn contradicts_checked<E>(
        &self,
        other: &Self,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<bool, E> {
        super::ConventionAssertionBorrowed::from(self)
            .contradicts_checked(super::ConventionAssertionBorrowed::from(other), checkpoint)
    }

    /// Independent fact component; a label occupies the whole-element slot.
    #[must_use]
    pub const fn fact_component(&self) -> Option<FactComponent> {
        let scope = match self {
            Self::Label { .. } => ConventionAssertionScope::Label,
            Self::ParameterLocation { index, .. } => {
                ConventionAssertionScope::ParameterLocation(*index)
            }
            Self::ReturnLocation { index, .. } => ConventionAssertionScope::ReturnLocation(*index),
            Self::StackCleanup { .. } => ConventionAssertionScope::StackCleanup,
        };
        scope.fact_component()
    }
    /// Known storage of a parameter or output.
    #[must_use]
    pub const fn storage(&self) -> Option<&ValueStorage> {
        match self {
            Self::ParameterLocation { storage, .. } | Self::ReturnLocation { storage, .. } => {
                Some(storage)
            }
            Self::Label { .. } | Self::StackCleanup { .. } => None,
        }
    }
    /// Contradictory known evidence about the same component.
    #[must_use]
    pub fn contradicts(&self, other: &Self) -> bool {
        self.contradicts_checked(other, &mut || Ok::<(), std::convert::Infallible>(()))
            .unwrap_or_else(|never| match never {})
    }
}

impl precision_wire_model::WireValue for ConventionAssertion {
    fn visit_root(
        &self,
        visitor: &mut precision_wire_model::NodeVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        precision_wire_model::WireValue::visit_root(
            &super::ConventionAssertionBorrowed::from(self),
            visitor,
        )
    }
}

impl precision_wire_model::WireObject for ConventionAssertion {
    fn visit_members(
        &self,
        visitor: &mut precision_wire_model::MemberVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        precision_wire_model::WireObject::visit_members(
            &super::ConventionAssertionBorrowed::from(self),
            visitor,
        )
    }

    fn visit_represented_members(
        &self,
        visitor: &mut precision_wire_model::RepresentedMemberVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        precision_wire_model::WireObject::visit_represented_members(
            &super::ConventionAssertionBorrowed::from(self),
            visitor,
        )
    }
}

impl Ord for ConventionAssertion {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.compare_checked(other, &mut || Ok::<(), std::convert::Infallible>(()))
            .unwrap_or_else(|never| match never {})
    }
}

impl PartialOrd for ConventionAssertion {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one scenario walked step by step under one account"
    )]
    fn checked_comparison_matches_all_variant_orders_and_stops() {
        use precision_abi::{StackLocation, StorageLocation, StoragePiece};
        use precision_binary_model::{BitCount, ByteDisplacement};
        #[derive(PartialEq, Eq, PartialOrd, Ord)]
        enum OriginalOrder<'a> {
            Label(&'a CallingConventionName),
            ParameterLocation(&'a ParameterIndex, &'a ValueStorage),
            ReturnLocation(&'a ReturnIndex, &'a ValueStorage),
            StackCleanup(&'a ByteCount),
        }
        fn original(value: &ConventionAssertion) -> OriginalOrder<'_> {
            match value {
                ConventionAssertion::Label { name } => OriginalOrder::Label(name),
                ConventionAssertion::ParameterLocation { index, storage } => {
                    OriginalOrder::ParameterLocation(index, storage)
                }
                ConventionAssertion::ReturnLocation { index, storage } => {
                    OriginalOrder::ReturnLocation(index, storage)
                }
                ConventionAssertion::StackCleanup { bytes } => OriginalOrder::StackCleanup(bytes),
            }
        }
        let storage = |offset| {
            ValueStorage::builder()
                .size(BitCount::new(32))
                .pieces(vec![
                    StoragePiece::builder()
                        .value_offset(BitCount::new(0))
                        .location(StorageLocation::Stack {
                            location: StackLocation::builder()
                                .offset(ByteDisplacement::new(offset))
                                .size(BitCount::new(32))
                                .build()
                                .unwrap(),
                        })
                        .build(),
                ])
                .build()
                .unwrap()
        };
        let values = [
            ConventionAssertion::Label {
                name: CallingConventionName::new("cdecl").unwrap(),
            },
            ConventionAssertion::Label {
                name: CallingConventionName::new("stdcall").unwrap(),
            },
            ConventionAssertion::ParameterLocation {
                index: ParameterIndex::new(0),
                storage: storage(0),
            },
            ConventionAssertion::ParameterLocation {
                index: ParameterIndex::new(0),
                storage: storage(4),
            },
            ConventionAssertion::ReturnLocation {
                index: ReturnIndex::new(0),
                storage: storage(0),
            },
            ConventionAssertion::StackCleanup {
                bytes: ByteCount::new(4),
            },
        ];
        for left in &values {
            for right in &values {
                let mut checks = 0;
                let actual = left
                    .compare_checked(right, &mut || {
                        checks += 1;
                        Ok::<_, usize>(())
                    })
                    .unwrap();
                assert_eq!(actual, original(left).cmp(&original(right)));
                assert_eq!(actual, left.cmp(right));
                for stop in 1..=checks {
                    let mut reached = 0;
                    assert_eq!(
                        left.compare_checked(right, &mut || {
                            reached += 1;
                            if reached == stop { Err(stop) } else { Ok(()) }
                        }),
                        Err(stop)
                    );
                }
                let mut conflict_checks = 0;
                let contradiction = left
                    .contradicts_checked(right, &mut || {
                        conflict_checks += 1;
                        Ok::<_, usize>(())
                    })
                    .unwrap();
                let expected = match (left, right) {
                    (
                        ConventionAssertion::Label { name: a },
                        ConventionAssertion::Label { name: b },
                    ) => a != b,
                    (
                        ConventionAssertion::StackCleanup { bytes: a },
                        ConventionAssertion::StackCleanup { bytes: b },
                    ) => a != b,
                    (
                        ConventionAssertion::ParameterLocation {
                            index: a,
                            storage: left,
                        },
                        ConventionAssertion::ParameterLocation {
                            index: b,
                            storage: right,
                        },
                    ) => a == b && left.conflicts_with(right),
                    (
                        ConventionAssertion::ReturnLocation {
                            index: a,
                            storage: left,
                        },
                        ConventionAssertion::ReturnLocation {
                            index: b,
                            storage: right,
                        },
                    ) => a == b && left.conflicts_with(right),
                    _ => false,
                };
                assert_eq!(contradiction, expected);
                assert_eq!(contradiction, left.contradicts(right));
                for stop in 1..=conflict_checks {
                    let mut reached = 0;
                    assert_eq!(
                        left.contradicts_checked(right, &mut || {
                            reached += 1;
                            if reached == stop { Err(stop) } else { Ok(()) }
                        }),
                        Err(stop)
                    );
                }
            }
        }
    }

    #[test]
    fn labels_and_cleanup_values_keep_independent_subjects_and_checked_serde() {
        let label = ConventionAssertion::Label {
            name: CallingConventionName::new("__fastcall").unwrap(),
        };
        let cleanup = ConventionAssertion::StackCleanup {
            bytes: ByteCount::new(0),
        };
        assert_eq!(label.fact_component(), None);
        assert_eq!(
            cleanup.fact_component(),
            Some(FactComponent::StackCleanup {})
        );
        assert_eq!(cleanup.storage(), None);
        assert!(!label.contradicts(&cleanup));
        assert!(cleanup.contradicts(&ConventionAssertion::StackCleanup {
            bytes: ByteCount::new(4)
        }));
        for value in [label, cleanup] {
            assert_eq!(
                serde_json::from_str::<ConventionAssertion>(
                    &serde_json::to_string(&value).unwrap()
                )
                .unwrap(),
                value
            );
        }
        assert!(
            serde_json::from_str::<ConventionAssertion>(
                r#"{"component":"stack_cleanup","bytes":"0","extra":1}"#
            )
            .is_err()
        );
    }
}
