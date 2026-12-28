use precision_static_analysis::StaticAnalysis;

use super::StoredReportIdentity;

/// One decoded stored report and the identity it was read under.
#[derive(Debug, bon::Builder)]
pub struct StoredReport {
    /// Identity of the stored bytes the report was decoded from.
    pub identity: StoredReportIdentity,
    /// The decoded report.
    pub report: std::sync::Arc<StaticAnalysis>,
    /// Bytes the report is charged for while it is retained, as `charge_retained_report` counts them.
    pub retained_bytes: u64,
}
