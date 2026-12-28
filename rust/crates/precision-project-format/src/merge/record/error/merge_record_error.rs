use precision_claims::{NamespaceId, Policy};
use precision_resource_bounds::ResourceBoundError;
use thiserror::Error;

use crate::{
    ClaimState, MergeProvenance, MergeRecordId, MergeSide, MergeSubjectDisposition,
    MergeSubjectKind, RecordError,
};

/// Refusal of canonical merge evidence or its bounded provenance union.
#[derive(Debug, Error)]
pub enum MergeRecordError {
    /// Canonical encoding or decoding failed.
    #[error("merge record encoding is refused")]
    Record(#[from] RecordError),
    /// Complete record exceeds its configured byte budget.
    #[error("merge record exceeds its configured bound")]
    Bound(#[from] ResourceBoundError),
    /// Historical evaluation has no actual parent values.
    #[error("merge evaluation has no actual parent values")]
    EvaluationParentsAbsent,
    /// Exact-record presence is asserted without a regenerated contest identity.
    #[error("merge evaluation records presence without a regenerated contest")]
    EvaluationRecordWithoutContest,
    /// Stored comparison creates no historical finding.
    #[error("merge evaluation disposition {disposition:?} is not a finding")]
    EvaluationNotFinding {
        /// Clean or exactly deferred disposition.
        disposition: MergeSubjectDisposition,
    },
    /// A historical finding lacks original commit metadata and its evaluator version.
    #[error("merge evaluation has no original merge provenance")]
    EvaluationProvenanceAbsent,
    /// Historical finding provenance describes a non-merge commit.
    #[error("merge evaluation provenance has only {count} parents")]
    EvaluationParentCount {
        /// Original commit parent count.
        count: usize,
    },
    /// Supplied metadata does not describe every parent actually evaluated by the producer.
    #[error("merge evaluation compared {expected} parents but provenance records {found}")]
    EvaluationProvenanceParentCount {
        /// Actual input count before canonical value deduplication.
        expected: usize,
        /// Supplied original commit parent count.
        found: usize,
    },
    /// A stored value set cannot come from the recorded original parent count.
    #[error(
        "merge evaluation has {values} distinct parent values but provenance records {parents} parents"
    )]
    EvaluationParentValuesCount {
        /// Distinct values after canonical deduplication.
        values: usize,
        /// Original parent count in the refused provenance.
        parents: usize,
    },
    /// Input membership cannot produce divergent driver evidence.
    #[error("input membership evaluation claims a contested driver record")]
    InputEvaluationContested,
    /// A project aggregate has no historical semantic subjects.
    #[error("project merge evaluation has no historical subjects")]
    ProjectEvaluationSubjectsAbsent,
    /// A project aggregate cannot contain another aggregate.
    #[error("project merge evaluation contains a nested project aggregate")]
    ProjectEvaluationNested,
    /// A refused evaluation is not a complete semantic leaf finding.
    #[error("project merge evaluation contains a not-evaluable record")]
    ProjectEvaluationNotEvaluable,
    /// A refusal attributes an evaluated merge to a different commit.
    #[error("not-evaluable evidence at {expected} has provenance for {found}")]
    NotEvaluableRevision {
        /// Merge named by the stable failure.
        expected: precision_version_control::RevisionId,
        /// Merge named by the supplied provenance.
        found: precision_version_control::RevisionId,
    },
    /// A refusal names a parent outside the original merge provenance.
    #[error("not-evaluable evidence names parent {index} of only {parents} original parents")]
    NotEvaluableParent {
        /// Refused zero-based original position.
        index: usize,
        /// Actual original parent count.
        parents: usize,
    },
    /// A virtual refusal names a parent outside its real contributor list.
    #[error("not-evaluable evidence names parent {index} of only {parents} virtual contributors")]
    NotEvaluableVirtualParent {
        /// Refused zero-based virtual position.
        index: usize,
        /// Supplied virtual contributor count.
        parents: usize,
    },
    /// A recorded resource error describes neither a reached limit nor an overflow.
    #[error("not-evaluable resource context is not a failure: {resource}")]
    NotEvaluableResource {
        /// Refused resource facts.
        #[source]
        resource: ResourceBoundError,
    },
    /// Driver evidence cannot stand in for a historical leaf finding.
    #[error("project merge evaluation contains a driver-only {subject:?} subject")]
    ProjectEvaluationDriverSubject {
        /// Rejected subject kind.
        subject: MergeSubjectKind,
    },
    /// The committed scoped tree does not match any actual parent's scoped tree.
    #[error("project merge evaluation has no parent matching the committed scoped tree")]
    ProjectEvaluationNoMatchingParent {
        /// Original committed scoped root.
        committed: Option<precision_version_control::RevisionId>,
        /// Proposed actual-parent scoped roots.
        parents: Vec<Option<precision_version_control::RevisionId>>,
    },
    /// An incomplete traversal cannot establish whole-project equality.
    #[error("the {side} project tree walk is incomplete")]
    ProjectEvaluationIncomplete {
        /// Original parent position or committed tree.
        side: MergeSide,
    },
    /// A supplied finding belongs to different original metadata.
    #[error("finding {record} does not retain the supplied merge provenance")]
    ProjectEvaluationProvenance {
        /// Rejected semantic finding identity.
        record: MergeRecordId,
        /// Complete metadata supplied to the project factory.
        expected: Box<MergeProvenance>,
        /// Complete metadata carried by the rejected finding.
        found: Vec<MergeProvenance>,
    },
    /// A deletion conflict has no claim in the ancestor.
    #[error("claim deletion conflict has an absent ancestor")]
    ClaimBaseAbsent,
    /// A deletion conflict retains no changed claim.
    #[error("claim deletion conflict has no retained claim")]
    ClaimKeptAbsent,
    /// The retained claim did not change from its ancestor.
    #[error("claim deletion conflict retains the unchanged {state:?} state")]
    ClaimUnchanged {
        /// Equal ancestor and retained state.
        state: ClaimState,
    },
    /// The policy alternatives do not describe a divergence.
    #[error("policy conflict has {count} distinct alternatives")]
    PolicyAlternatives {
        /// Distinct policy count after canonical deduplication.
        count: usize,
    },
    /// A policy conflict would choose an asymmetric effective value.
    #[error("policy conflict does not retain the base or default policy")]
    PolicyKeptValue {
        /// Required symmetric effective value.
        expected: Box<Policy>,
        /// Rejected effective value.
        kept: Box<Policy>,
    },
    /// The selections do not describe a divergence.
    #[error("selection conflict has {count} distinct alternatives")]
    SelectionAlternatives {
        /// Distinct selection count after canonical deduplication.
        count: usize,
    },
    /// A retained selection belongs to a different namespace.
    #[error("merge selection belongs to {found:?} instead of {expected:?}")]
    SelectionNamespace {
        /// Record subject namespace.
        expected: NamespaceId,
        /// Namespace of a retained selection.
        found: NamespaceId,
    },
    /// Provenance cannot be combined across distinct semantic records.
    #[error("merge records {left} and {right} describe different evidence")]
    EvidenceMismatch {
        /// Identity of the first record.
        left: MergeRecordId,
        /// Identity of the other record.
        right: MergeRecordId,
    },
}
