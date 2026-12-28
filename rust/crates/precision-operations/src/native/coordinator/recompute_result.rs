use precision_claims::NamespaceId;
use std::sync::Arc;

/// Actual independently handled outcome of one selected producer.
#[derive(Debug, bon::Builder)]
pub struct RecomputeResult {
    /// Original reconstruction or execution view observed for this outcome.
    pub observed_revision: precision_journal::AnalysisRevision,
    /// Exact selected immutable recipe.
    pub namespace: NamespaceId,
    /// Host-accepted publication response or original walkable refusal.
    pub outcome: Result<crate::QualifiedAnalysisResult, Arc<crate::OperationError>>,
}
