use precision_claims::{NamespaceId, Policy, SelectedAnalysis};
use precision_resource_bounds::ResourceBoundError;
use thiserror::Error;

use crate::{MergeRecordError, MergeSubjectKind, RecordError};

/// Refusal of an immutable merge review or its applied resolution.
#[derive(Debug, Error)]
pub enum MergeReviewError {
    /// Canonical encoding or decoding failed.
    #[error("merge review encoding is refused")]
    Record(#[from] RecordError),
    /// Retained evidence is refused by its checked record codec.
    #[error("the reviewed merge evidence is refused")]
    Evidence(#[from] MergeRecordError),
    /// Complete review exceeds its configured byte budget.
    #[error("merge review exceeds its configured bound")]
    Bound(#[from] ResourceBoundError),
    /// Applied action targets another semantic subject kind.
    #[error("merge resolution targets {found:?} instead of {expected:?}")]
    ResolutionKind {
        /// Subject described by the retained evidence.
        expected: MergeSubjectKind,
        /// Subject targeted by the action.
        found: MergeSubjectKind,
    },
    /// Chosen policy is absent from the reviewed evidence.
    #[error("the chosen policy is absent from the merge evidence")]
    PolicyValueNotRecorded {
        /// Rejected effective policy.
        value: Box<Policy>,
    },
    /// A chosen recipe belongs to another namespace.
    #[error("the chosen recipe belongs to {found:?} instead of {expected:?}")]
    SelectionNamespace {
        /// Reviewed namespace.
        expected: NamespaceId,
        /// Namespace of the chosen selection.
        found: NamespaceId,
    },
    /// Chosen recipe is absent from the reviewed evidence.
    #[error("the chosen selection is absent from the merge evidence for {namespace:?}")]
    SelectionValueNotRecorded {
        /// Reviewed namespace.
        namespace: NamespaceId,
        /// Rejected selection, retaining the exact request and attribution.
        value: Option<Box<SelectedAnalysis>>,
    },
}
