use bon::Builder;
use precision_journal::{StoredReport, StoredReportIdentity};
use precision_static_analysis::StaticAnalysis;

use super::StaticCacheOutcome;

/// Accepted native report with its observable reuse or publication outcome.
#[derive(Debug, Builder)]
#[builder(start_fn(vis = "pub(crate)"), builder_type(vis = "pub(crate)"))]
pub struct StaticAnalysisResult {
    report: StaticAnalysis,
    cache: StaticCacheOutcome,
    /// The stored report that holds this one, when the cache holds it.
    stored: Option<StoredReportIdentity>,
    /// Bytes the report is charged for while it is retained, when counted.
    retained_bytes: Option<u64>,
}

impl StaticAnalysisResult {
    /// Native snapshot report.
    pub const fn report(&self) -> &StaticAnalysis {
        &self.report
    }

    /// Reuse or atomic publication outcome.
    pub const fn cache(&self) -> &StaticCacheOutcome {
        &self.cache
    }

    /// Consumes the outcome while retaining the complete native report.
    pub fn into_report(self) -> StaticAnalysis {
        self.report
    }

    /// The report under the identity it is stored with, when the cache holds it.
    pub(crate) fn into_stored(self) -> Option<StoredReport> {
        let report = self.report;
        self.stored
            .zip(self.retained_bytes)
            .map(|(identity, retained_bytes)| {
                StoredReport::builder()
                    .identity(identity)
                    .report(std::sync::Arc::new(report))
                    .retained_bytes(retained_bytes)
                    .build()
            })
    }
}
