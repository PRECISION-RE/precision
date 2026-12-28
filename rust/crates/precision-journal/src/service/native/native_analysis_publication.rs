use precision_static_analysis::StaticAnalysis;

use super::{StaticCacheOutcome, StoredReportIdentity};
use crate::PublicationOutcome;

/// Accepted analysis and actual durable publication outcomes.
#[derive(Debug)]
pub struct NativeAnalysisPublication {
    /// Report returned by the accepted pass.
    pub report: StaticAnalysis,
    /// Result of cache reuse or publication.
    pub cache: StaticCacheOutcome,
    /// The stored report that holds the returned one, when the cache holds it after this publication.
    pub stored: Option<StoredReportIdentity>,
    /// Bytes the report is charged for while it is retained.
    pub retained_bytes: u64,
    /// Namespace publication for a qualified request.
    pub namespace: Option<PublicationOutcome>,
}
