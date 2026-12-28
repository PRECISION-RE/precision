use crate::AnalysisRevision;

/// The revision, the selection count and the catalogue totals, read from the manifest and the root row alone.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, precision_wire_model_derive::WireModel)]
#[wire(view = AnalysisSummaryView)]
pub struct AnalysisSummary {
    /// Coherent revision the totals were read under.
    pub revision: AnalysisRevision,
    /// Number of selected analyses in the manifest.
    pub selected: usize,
    /// Number of namespace headers the catalogue holds.
    pub namespace_count: u64,
    /// Sum of the key and value bytes of every namespace row.
    pub cumulative_bytes: u64,
}
