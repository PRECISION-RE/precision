use std::sync::Arc;

use precision_journal::{StoredReport, StoredReportIdentity};

use super::report_index::ReportIndex;

/// One stored report kept for the queries, with the lookups built from it.
#[derive(Debug)]
pub struct QueryReport {
    stored: StoredReport,
    index: Arc<ReportIndex>,
}

impl QueryReport {
    pub(crate) fn new(stored: StoredReport) -> Self {
        let index = Arc::new(ReportIndex::new(&stored.report));
        Self { stored, index }
    }

    /// A later write of the same bytes shares the decoded data and index with existing views.
    pub(super) fn rewritten(&self, identity: StoredReportIdentity) -> Self {
        let stored = StoredReport::builder()
            .identity(identity)
            .report(Arc::clone(&self.stored.report))
            .retained_bytes(self.stored.retained_bytes)
            .build();
        Self {
            stored,
            index: Arc::clone(&self.index),
        }
    }

    /// The stored report and the identity it was read under.
    #[must_use]
    pub const fn stored(&self) -> &StoredReport {
        &self.stored
    }

    pub(super) fn index(&self) -> &ReportIndex {
        &self.index
    }
}
