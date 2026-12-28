use precision_contract::precision::{analysis::v1 as wire, annotation::v1 as annotation};

/// Variable-size native reply data projected before publication.
#[derive(bon::Builder)]
pub(crate) struct PreparedNativeProjection {
    pub namespace_id: String,
    pub read_revision: annotation::AnalysisRevision,
    pub report: wire::AnalyzeStaticResponse,
}
