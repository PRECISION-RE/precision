use super::ConflictAttention;
use precision_journal::CurrentConflictEvidence;
use precision_project_format::ConflictReviewRevision;

/// Complete current arbitration evidence with its revision and review attention.
#[derive(Debug, Clone, PartialEq, Eq, bon::Builder)]
pub struct CurrentConflict {
    evidence: CurrentConflictEvidence,
    revision: ConflictReviewRevision,
    attention: ConflictAttention,
}
impl CurrentConflict {
    /// Complete original participants and applicable policy from one snapshot.
    #[must_use]
    pub const fn evidence(&self) -> &CurrentConflictEvidence {
        &self.evidence
    }
    /// Exact evidence token required by an acknowledgement request.
    #[must_use]
    pub const fn revision(&self) -> ConflictReviewRevision {
        self.revision
    }
    /// Current review attention; acknowledgement does not resolve a fact.
    #[must_use]
    pub const fn attention(&self) -> ConflictAttention {
        self.attention
    }
}
