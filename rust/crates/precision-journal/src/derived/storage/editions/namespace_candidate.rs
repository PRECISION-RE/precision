use precision_claims::{Claim, NamespaceId, NativeQualification, ReadCertificate};

use crate::derived::catalog_namespace::not_loaded;
use crate::derived::{CatalogNamespace, DerivedNamespace, DerivedRecipe, NamespaceEvidenceMemo};
use crate::{AnalysisRevision, DerivedError};

/// Actual publication inputs borrowed without reconstructing another complete namespace.
#[derive(Debug, Clone, Copy, bon::Builder)]
pub(in crate::derived::storage) struct NamespaceCandidate<'candidate> {
    pub(super) recipe: &'candidate DerivedRecipe,
    pub(super) claims: &'candidate [Claim],
    pub(super) reads: &'candidate ReadCertificate,
    pub(super) qualification: Option<&'candidate NativeQualification>,
    pub(super) read_revision: Option<AnalysisRevision>,
    pub(super) evidence: Option<NamespaceEvidenceMemo>,
}

impl<'candidate> From<&'candidate DerivedNamespace> for NamespaceCandidate<'candidate> {
    fn from(candidate: &'candidate DerivedNamespace) -> Self {
        Self::builder()
            .recipe(&candidate.recipe)
            .claims(&candidate.claims)
            .reads(&candidate.reads)
            .maybe_qualification(candidate.qualification.as_ref())
            .maybe_read_revision(candidate.read_revision)
            .maybe_evidence(candidate.evidence)
            .build()
    }
}

impl<'candidate> NamespaceCandidate<'candidate> {
    /// Borrows complete candidate parts already retained by the actual catalogue writer.
    ///
    /// # Errors
    /// An item part required for publication was left in storage.
    pub(in crate::derived::storage) fn from_catalog(
        namespace: NamespaceId,
        candidate: &'candidate CatalogNamespace,
    ) -> Result<Self, DerivedError> {
        let claims = candidate
            .claims()
            .ok_or_else(|| not_loaded(namespace, "claims"))?;
        let reads = candidate
            .reads()
            .ok_or_else(|| not_loaded(namespace, "reads"))?;
        let qualification = candidate
            .qualification
            .loaded()
            .ok_or_else(|| not_loaded(namespace, "qualification"))?
            .as_ref();
        Ok(Self::builder()
            .recipe(candidate.recipe())
            .claims(claims)
            .reads(reads)
            .maybe_qualification(qualification)
            .maybe_read_revision(candidate.read_revision())
            .maybe_evidence(candidate.evidence())
            .build())
    }
}
