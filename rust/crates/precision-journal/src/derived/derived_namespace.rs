use super::{DerivedRecipe, NamespaceEvidenceMemo, NamespaceState};
use precision_claims::{Claim, ReadCertificate};
use serde::{Deserialize, Serialize};

/// One producer's complete replaceable output scope and execution certificate.
#[derive(Debug, Clone, PartialEq, Eq, bon::Builder, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DerivedNamespace {
    /// Actual realisation and reconstruction metadata.
    pub recipe: DerivedRecipe,
    /// Original admitted semantic assertions, including losing standings.
    pub claims: Vec<Claim>,
    /// Complete reads, including successful empty executions.
    pub reads: ReadCertificate,
    /// Original native witnesses and typed per-instruction refusals.
    pub qualification: Option<precision_static_analysis::NativeQualification>,
    /// Original accepted execution view, absent before a complete result exists.
    pub read_revision: Option<super::AnalysisRevision>,
    /// Current arbitration eligibility.
    pub state: NamespaceState,
    /// Evidence memo, present exactly when the namespace is qualified; set by the publication that computes it.
    #[builder(skip)]
    pub(crate) evidence: Option<NamespaceEvidenceMemo>,
}
