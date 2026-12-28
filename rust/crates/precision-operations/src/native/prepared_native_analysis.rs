use precision_binary_model::InputIdentity;
use precision_claims::NamespaceId;
use precision_journal::AnalysisRevision;
use precision_static_analysis::StaticAnalysis;

/// Original hosted preparation data before report or namespace publication.
#[derive(Debug, Clone, Copy, bon::Builder)]
pub struct PreparedNativeAnalysis<'a> {
    /// Actual input used by the execution.
    pub input: InputIdentity,
    /// Exact recipe namespace prepared by the registered native factory.
    pub namespace: NamespaceId,
    /// Original coherent execution read view.
    pub read_revision: AnalysisRevision,
    /// Complete discovery report retained during preparation.
    pub report: &'a StaticAnalysis,
    /// Actual report-cache disposition awaiting host acceptance.
    pub cache: super::NativeCachePreparation<'a>,
}
