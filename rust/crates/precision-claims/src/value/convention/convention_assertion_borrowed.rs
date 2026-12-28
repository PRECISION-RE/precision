use std::cmp::Ordering;

use precision_abi::{CallingConventionName, ParameterIndex, ReturnIndex, ValueStorage};
use precision_binary_model::ByteCount;

use super::{ConventionAssertion, convention_assertion_kind::ConventionAssertionKind};

/// Borrowed semantic fields shared by owned and scoped convention assertions.
#[derive(Debug, Clone, Copy, serde::Serialize, precision_wire_model_derive::WireModel)]
#[serde(tag = "component", rename_all = "snake_case")]
#[wire(view = ConventionAssertionBorrowedWireView)]
pub(crate) enum ConventionAssertionBorrowed<'a> {
    Label {
        name: &'a CallingConventionName,
    },
    ParameterLocation {
        index: ParameterIndex,
        storage: &'a ValueStorage,
    },
    ReturnLocation {
        index: ReturnIndex,
        storage: &'a ValueStorage,
    },
    StackCleanup {
        bytes: ByteCount,
    },
}

impl<'a> From<&'a ConventionAssertion> for ConventionAssertionBorrowed<'a> {
    fn from(value: &'a ConventionAssertion) -> Self {
        match value {
            ConventionAssertion::Label { name } => Self::Label { name },
            ConventionAssertion::ParameterLocation { index, storage } => Self::ParameterLocation {
                index: *index,
                storage,
            },
            ConventionAssertion::ReturnLocation { index, storage } => Self::ReturnLocation {
                index: *index,
                storage,
            },
            ConventionAssertion::StackCleanup { bytes } => Self::StackCleanup { bytes: *bytes },
        }
    }
}

impl<'a> ConventionAssertionBorrowed<'a> {
    /// Known storage for a parameter or return assertion.
    pub(crate) const fn storage(self) -> Option<&'a ValueStorage> {
        match self {
            Self::ParameterLocation { storage, .. } | Self::ReturnLocation { storage, .. } => {
                Some(storage)
            }
            Self::Label { .. } | Self::StackCleanup { .. } => None,
        }
    }

    /// Compares the semantic fields under the original checkpoint.
    pub(crate) fn compare_checked<E>(
        self,
        other: Self,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Ordering, E> {
        checkpoint()?;
        let kind = ConventionAssertionKind::from(self).cmp(&ConventionAssertionKind::from(other));
        if kind != Ordering::Equal {
            return Ok(kind);
        }
        match (self, other) {
            (Self::Label { name: left }, Self::Label { name: right }) => {
                left.compare_checked(right, checkpoint)
            }
            (
                Self::ParameterLocation {
                    index: left_index,
                    storage: left,
                },
                Self::ParameterLocation {
                    index: right_index,
                    storage: right,
                },
            ) => {
                let order = left_index.cmp(&right_index);
                if order == Ordering::Equal {
                    left.compare_checked(right, checkpoint)
                } else {
                    Ok(order)
                }
            }
            (
                Self::ReturnLocation {
                    index: left_index,
                    storage: left,
                },
                Self::ReturnLocation {
                    index: right_index,
                    storage: right,
                },
            ) => {
                let order = left_index.cmp(&right_index);
                if order == Ordering::Equal {
                    left.compare_checked(right, checkpoint)
                } else {
                    Ok(order)
                }
            }
            (Self::StackCleanup { bytes: left }, Self::StackCleanup { bytes: right }) => {
                Ok(left.cmp(&right))
            }
            _ => Ok(kind),
        }
    }

    /// Tests contradictory semantic evidence under the original checkpoint.
    pub(crate) fn contradicts_checked<E>(
        self,
        other: Self,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<bool, E> {
        checkpoint()?;
        match (self, other) {
            (Self::Label { name: left }, Self::Label { name: right }) => {
                Ok(left.compare_checked(right, checkpoint)? != Ordering::Equal)
            }
            (Self::StackCleanup { bytes: left }, Self::StackCleanup { bytes: right }) => {
                Ok(left != right)
            }
            (
                Self::ParameterLocation {
                    index: left_index,
                    storage: left,
                },
                Self::ParameterLocation {
                    index: right_index,
                    storage: right,
                },
            ) => {
                if left_index == right_index {
                    left.conflicts_with_checked(right, checkpoint)
                } else {
                    Ok(false)
                }
            }
            (
                Self::ReturnLocation {
                    index: left_index,
                    storage: left,
                },
                Self::ReturnLocation {
                    index: right_index,
                    storage: right,
                },
            ) => {
                if left_index == right_index {
                    left.conflicts_with_checked(right, checkpoint)
                } else {
                    Ok(false)
                }
            }
            _ => Ok(false),
        }
    }
}
