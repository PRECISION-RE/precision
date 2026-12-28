use precision_binary_model::InputIdentity;

use crate::{AnalysisRevision, DerivedCatalog, Sequence};

/// Owned metadata and the canonical identity computed during its admitted census.
pub(crate) struct CatalogRead {
    /// Owned namespace metadata and selectively loaded item parts.
    pub(crate) catalog: DerivedCatalog,
    /// Canonical selection/outcome identity of this exact census.
    pub(crate) view: InputIdentity,
}

impl CatalogRead {
    /// Coherent revision from this census and the same transaction's canonical sequence.
    pub(crate) fn revision(&self, canonical: Sequence) -> AnalysisRevision {
        AnalysisRevision::builder()
            .canonical(canonical)
            .incarnation(self.catalog.incarnation)
            .derived(self.catalog.revision)
            .view(self.view)
            .build()
    }
}
