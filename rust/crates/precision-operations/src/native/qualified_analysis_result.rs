use precision_claims::NamespaceId;
use precision_journal::{AnalysisRevision, PublicationOutcome};

/// Host-accepted report with its exact execution view and native scope outcome.
#[derive(Debug, bon::Builder)]
pub struct QualifiedAnalysisResult {
    /// Actual original input used by the qualified execution.
    pub input: precision_binary_model::InputIdentity,
    /// Exact owned recipe.
    pub namespace: NamespaceId,
    /// Coherent view actually used by execution.
    pub read_revision: AnalysisRevision,
    /// Original native report with its report-cache outcome.
    pub analysis: crate::StaticAnalysisResult,
    /// Actual atomic namespace outcome.
    pub publication: PublicationOutcome,
}
