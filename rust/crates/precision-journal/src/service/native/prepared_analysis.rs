use bon::Builder;
use precision_static_analysis::StaticAnalysis;

use super::PreparedDisposition;

/// Hosted preparation without any publication side effect.
#[derive(Debug, Builder)]
#[builder(start_fn(vis = "pub(super)"), builder_type(vis = "pub(super)"))]
pub struct PreparedAnalysis {
    pub(super) report: StaticAnalysis,
    pub(super) disposition: PreparedDisposition,
    pub(super) namespace: Option<super::prepared_namespace::PreparedNamespace>,
    /// The stored report the prepared one was read from.
    pub(super) stored: Option<super::StoredReportIdentity>,
    /// Bytes the report is charged for while it is retained.
    pub(super) retained_bytes: u64,
}

impl PreparedAnalysis {
    /// The complete native report, available for admitted response projection.
    #[must_use]
    pub const fn report(&self) -> &StaticAnalysis {
        &self.report
    }

    /// Whether the actual pass prepared a qualified namespace.
    #[must_use]
    pub const fn is_qualified(&self) -> bool {
        self.namespace.is_some()
    }

    /// The actual cache outcome before publication.
    #[must_use]
    pub fn cache(&self) -> super::NativeCachePreparation<'_> {
        match &self.disposition {
            PreparedDisposition::Complete(outcome) => {
                super::NativeCachePreparation::Complete(outcome)
            }
            PreparedDisposition::Publish { key, .. } => {
                super::NativeCachePreparation::Publish(key.witness())
            }
        }
    }
}
