use precision_claims::{Claim, Conflict, KindPolicy};

/// Current conflict, applicable policy and every original active participant from one arbitration snapshot.
#[derive(Debug, Clone, PartialEq, Eq, bon::Builder, serde::Serialize)]
pub struct CurrentConflictEvidence {
    conflict: Conflict,
    policy: KindPolicy,
    claims: Vec<Claim>,
    #[serde(skip_serializing_if = "Option::is_none")]
    analysis: Option<precision_claims::ExaminedAnalysis>,
    /// Stored files of the examined evidence the analysis references; written with the review, never serialized.
    #[serde(skip)]
    #[builder(default)]
    evidence_files: Vec<precision_project_format::StoredEvidence>,
}
impl CurrentConflictEvidence {
    /// Stored files of the examined evidence, the root and chunk files of each referenced namespace.
    #[must_use]
    pub fn evidence_files(&self) -> &[precision_project_format::StoredEvidence] {
        &self.evidence_files
    }
    /// Actual examined coherent view with every selected qualified participant owner.
    #[must_use]
    pub const fn analysis(&self) -> Option<&precision_claims::ExaminedAnalysis> {
        self.analysis.as_ref()
    }

    /// Complete semantic evidence identity, including original qualified namespace witnesses.
    ///
    /// # Errors
    /// Original canonical evidence encoding failure.
    pub fn review_revision(
        &self,
    ) -> Result<
        precision_project_format::ConflictReviewRevision,
        precision_project_format::RecordError,
    > {
        precision_project_format::ConflictReviewRevision::of_analysis_evidence(
            &self.conflict,
            &self.policy,
            &self.claims,
            self.analysis(),
        )
    }
    /// Exact computed arbitration evidence.
    #[must_use]
    pub const fn conflict(&self) -> &Conflict {
        &self.conflict
    }
    /// Effective policy for the complete conflict fact slot.
    #[must_use]
    pub const fn policy(&self) -> &KindPolicy {
        &self.policy
    }
    /// Complete original active claims in conflict participant identifier order.
    #[must_use]
    pub fn claims(&self) -> &[Claim] {
        &self.claims
    }
}
