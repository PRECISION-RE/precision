use precision_project_format::ProjectManifest;

use crate::{AnalysisRevision, DerivedCatalog};

/// The manifest and the namespace headers of one committed store snapshot, with the revision of that snapshot.
///
/// A decision made from the headers is bound to the revision: a writer that applies it checks that the store is still
/// at the revision before it trusts the decision.
#[derive(Debug, Clone)]
pub struct SelectionHeaders {
    /// The project manifest of the snapshot, which holds the selected analyses.
    pub manifest: ProjectManifest,
    /// The catalogue of the snapshot with its headers and no item row.
    pub catalog: DerivedCatalog,
    /// The analysis revision of the snapshot.
    pub revision: AnalysisRevision,
}
