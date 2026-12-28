use precision_binary_model::InputIdentity;

use super::super::namespace_candidate::NamespaceCandidate;
use crate::AnalysisRevision;
#[cfg(test)]
use crate::derived::NamespaceHeader;
use crate::derived::{DerivedNamespace, DerivedRecipe, NamespaceEvidenceMemo};

/// Fixed producing fields borrowing the actual recipe, independently of logical lifecycle state.
#[derive(Debug)]
pub(super) struct ProductionMetadata<'recipe> {
    pub(super) recipe: &'recipe DerivedRecipe,
    pub(super) read_revision: Option<AnalysisRevision>,
    pub(super) mapping: Option<InputIdentity>,
    pub(super) evidence: Option<NamespaceEvidenceMemo>,
}

#[cfg(test)]
impl<'recipe> From<&'recipe NamespaceHeader> for ProductionMetadata<'recipe> {
    fn from(header: &'recipe NamespaceHeader) -> Self {
        Self {
            recipe: &header.recipe,
            read_revision: header.read_revision,
            mapping: header.mapping,
            evidence: header.evidence,
        }
    }
}

impl<'recipe> From<&'recipe DerivedNamespace> for ProductionMetadata<'recipe> {
    fn from(candidate: &'recipe DerivedNamespace) -> Self {
        Self::from(NamespaceCandidate::from(candidate))
    }
}

impl<'recipe> From<NamespaceCandidate<'recipe>> for ProductionMetadata<'recipe> {
    fn from(candidate: NamespaceCandidate<'recipe>) -> Self {
        Self {
            recipe: candidate.recipe,
            read_revision: candidate.read_revision,
            mapping: candidate
                .qualification
                .map(|qualification| qualification.mapping),
            evidence: candidate.evidence,
        }
    }
}
