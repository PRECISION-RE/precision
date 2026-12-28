//! The outcome of a namespace whose own verification does not fit the pass memory.
//!
//! A per-row or per-namespace minimum that the pass memory cannot admit is a resource of that namespace, never
//! established damage and never a refusal of the open: the namespace is reported with the operation that could not run,
//! the bound, the limit and the figure it needs, and nothing of it is served until a larger pass memory verifies it.

use precision_claims::NamespaceId;
use precision_resource_bounds::{ResourceBound, ResourceBoundError};

use crate::derived::DerivedError;

/// The operation of a namespace that the pass memory could not admit.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
    precision_wire_model_derive::WireModel,
)]
#[wire(view = UnverifiedOperationView)]
pub enum UnverifiedOperation {
    /// The bounded validation of the header row of the namespace: nothing of the header is known.
    HeaderValidation,
    /// The attestation row of the namespace, longer than the pass memory by its key and its value.
    AttestationRow,
    /// The validation of an item row longer than the pass memory: the header is known, its rows are not verified.
    RowValidation,
}

/// The size the operation needs, labelled by how it was learned.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
    precision_wire_model_derive::WireModel,
)]
#[wire(view = UnverifiedFigureView)]
pub enum UnverifiedFigure {
    /// A stored length known before anything was copied.
    Exact(u64),
    /// The scratch of the codec at the first crossing of the limit: the operation needs at least this much.
    LowerBound(u64),
}

impl UnverifiedFigure {
    /// The number of bytes, whatever its label.
    #[must_use]
    pub const fn bytes(self) -> u64 {
        match self {
            Self::Exact(bytes) | Self::LowerBound(bytes) => bytes,
        }
    }
}

/// A namespace that could not be verified in the pass memory, keyed by its route.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
    precision_wire_model_derive::WireModel,
)]
#[wire(view = NamespaceUnverifiedView)]
pub struct NamespaceUnverified {
    /// The namespace, named by its route key and never by a decoded header.
    pub namespace: NamespaceId,
    /// The operation that could not run.
    pub operation: UnverifiedOperation,
    /// The pass memory in force.
    pub limit: u64,
    /// What the operation needs.
    pub figure: UnverifiedFigure,
}

impl NamespaceUnverified {
    /// The outcome a pass memory refusal of `operation` on `namespace` is, `None` for any other refusal.
    ///
    /// A checked stored extent retains its exact figure. A scratch refusal records the first crossing.
    pub(crate) fn of_refusal(
        namespace: NamespaceId,
        operation: UnverifiedOperation,
        refusal: &DerivedError,
    ) -> Option<Self> {
        match refusal {
            DerivedError::NamespaceUnverified { outcome }
                if outcome.namespace == namespace && outcome.operation == operation =>
            {
                Some(*outcome)
            }
            other => Self::pass_memory_figure(other).map(|(limit, figure)| Self {
                namespace,
                operation,
                limit,
                figure,
            }),
        }
    }

    /// Replaces the original error with its classified outcome in one reply.
    pub(crate) fn resolve_refusal(
        namespace: NamespaceId,
        operation: UnverifiedOperation,
        refusal: DerivedError,
    ) -> Result<Self, DerivedError> {
        match refusal {
            DerivedError::NamespaceUnverified { outcome }
                if outcome.namespace == namespace && outcome.operation == operation =>
            {
                Ok(outcome)
            }
            DerivedError::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit,
                attempted,
            }) => Ok(Self {
                namespace,
                operation,
                limit,
                figure: UnverifiedFigure::LowerBound(attempted),
            }),
            refusal => Err(refusal),
        }
    }

    /// Whether `refusal` states that the pass memory cannot check `namespace`, whatever the operation.
    pub(crate) fn holds(namespace: &NamespaceId, refusal: &DerivedError) -> bool {
        match refusal {
            DerivedError::NamespaceUnverified { outcome } => outcome.namespace == *namespace,
            other => Self::pass_memory_figure(other).is_some(),
        }
    }

    pub(super) fn pass_memory_figure(refusal: &DerivedError) -> Option<(u64, UnverifiedFigure)> {
        match refusal {
            DerivedError::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit,
                attempted,
            }) => Some((*limit, UnverifiedFigure::LowerBound(*attempted))),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use precision_binary_model::InputIdentity;

    use super::*;

    #[test]
    fn every_memory_refusal_of_a_namespace_holds_it_and_no_other_namespace() {
        let [held, other] = [b"held".as_slice(), b"other"]
            .map(|name| NamespaceId::new(InputIdentity::of_content(name)));
        for operation in [
            UnverifiedOperation::HeaderValidation,
            UnverifiedOperation::AttestationRow,
            UnverifiedOperation::RowValidation,
        ] {
            let outcome = NamespaceUnverified {
                namespace: held,
                operation,
                limit: 100,
                figure: UnverifiedFigure::Exact(101),
            };
            let refusal = DerivedError::NamespaceUnverified { outcome };
            assert!(NamespaceUnverified::holds(&held, &refusal), "{operation:?}");
            assert!(
                !NamespaceUnverified::holds(&other, &refusal),
                "{operation:?}"
            );
        }
        let limit_reached = |bound| {
            DerivedError::Bound(ResourceBoundError::LimitReached {
                bound,
                limit: 100,
                attempted: 101,
            })
        };
        assert!(NamespaceUnverified::holds(
            &held,
            &limit_reached(ResourceBound::PassMemory)
        ));
        assert!(!NamespaceUnverified::holds(
            &held,
            &limit_reached(ResourceBound::EntryCount)
        ));
    }
}
