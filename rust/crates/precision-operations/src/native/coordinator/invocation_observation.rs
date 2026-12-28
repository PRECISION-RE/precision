use precision_claims::NamespaceId;
use precision_journal::AnalysisRevision;

/// Selected producer observation bound to its actual original examined view.
#[derive(Debug, Clone, bon::Builder)]
pub struct InvocationObservation {
    /// Exact selected recipe identity.
    pub namespace: NamespaceId,
    /// Original view of reconstruction refusal or admitted invocation.
    pub revision: AnalysisRevision,
    /// Actual session invocation state, independent of proof eligibility.
    pub state: super::InvocationState,
}
