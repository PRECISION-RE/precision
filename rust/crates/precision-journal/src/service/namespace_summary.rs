use precision_binary_model::InputIdentity;
use precision_claims::NamespaceId;
use precision_resource_bounds::{ResourceBound, ResourceBounds, RunAttestation};

use crate::AnalysisRevision;
use crate::derived::{
    DerivedRecipe, NamespaceHeader, NamespaceState, PendingCause, RetentionHold, hold_for_header,
};

/// One namespace header: its recipe, state, execution view, row counts and content digests, with no item row.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, precision_wire_model_derive::WireModel)]
#[wire(view = NamespaceSummaryView)]
pub struct NamespaceSummary {
    /// Namespace the header belongs to.
    pub namespace: NamespaceId,
    /// Actual realisation and reconstruction metadata.
    pub recipe: DerivedRecipe,
    /// Current arbitration eligibility.
    pub state: NamespaceState,
    /// Original accepted execution view, absent before a complete result exists.
    pub read_revision: Option<AnalysisRevision>,
    /// Number of claim rows.
    pub claim_rows: u64,
    /// Number of read observation rows.
    pub read_rows: u64,
    /// Number of reference rows.
    pub reference_rows: u64,
    /// Number of return read rows.
    pub return_read_rows: u64,
    /// Number of return query rows.
    pub return_query_rows: u64,
    /// Number of refusal rows.
    pub refusal_rows: u64,
    /// Digest of the item rows in key order.
    pub content_digest: InputIdentity,
    /// Last confirmed payload digest, absent when no trusted baseline is available.
    pub confirmed_content_digest: Option<InputIdentity>,
    /// The attestation of the run that produced the namespace, present once it has a read revision.
    pub producing_resources: Option<RunAttestation>,
    /// Key and value bytes of the item and index rows of the namespace.
    pub bytes: u64,
    /// Sum of the stored value lengths of the item rows of the namespace: its pass memory.
    pub memory: u64,
    /// Whether `bytes` was checked exactly against the rows when the project was opened. It is not when the retained
    /// memory exceeds the pass memory: a claim row too long to build leaves its element row unread, and the figure is
    /// then only checked as a lower bound.
    pub bytes_verified: bool,
    /// Qualification mapping identity, present exactly when the namespace is qualified.
    pub qualification_mapping: Option<InputIdentity>,
    /// The bound a namespace held by a retention bound is held by, with the limit in force and the size it retains
    /// in that bound's unit; derived from the header and the bounds when the page is read, never stored.
    pub retention: Option<RetentionHold>,
}

impl NamespaceSummary {
    /// The summary of the header of `namespace`.
    pub(crate) fn of(
        namespace: NamespaceId,
        header: NamespaceHeader,
        producing_resources: Option<RunAttestation>,
        bounds: &ResourceBounds,
    ) -> Self {
        let retention = match &header.state {
            NamespaceState::Pending {
                cause: PendingCause::RetentionBound { limit },
            } => Some(hold_for_header(&header, *limit, bounds)),
            _ => None,
        };
        Self {
            namespace,
            recipe: header.recipe,
            state: header.state,
            read_revision: header.read_revision,
            claim_rows: header.counts.claims,
            read_rows: header.counts.reads,
            reference_rows: header.counts.references,
            return_read_rows: header.counts.return_reads,
            return_query_rows: header.counts.return_queries,
            refusal_rows: header.counts.refusals,
            content_digest: header.content_digest,
            confirmed_content_digest: header.confirmed_content_digest,
            producing_resources,
            bytes: header.bytes,
            memory: header.memory,
            bytes_verified: header.memory <= bounds.limit(ResourceBound::PassMemory),
            qualification_mapping: header.mapping,
            retention,
        }
    }
}
