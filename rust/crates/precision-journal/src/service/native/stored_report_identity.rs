use precision_binary_model::InputIdentity;

use crate::service::journal_instance_id::JournalInstanceId;
use crate::{CacheKey, Sequence};

/// Identity of one stored static report.
#[derive(Debug, Clone, PartialEq, Eq, bon::Builder)]
#[builder(start_fn(vis = "pub(super)"), builder_type(vis = "pub(super)"))]
pub struct StoredReportIdentity {
    /// Write orders are local to the cache of a single journal.
    journal: JournalInstanceId,
    key: CacheKey,
    content: InputIdentity,
    /// Place of the stored row in the write order of the cache.
    written: Sequence,
}

impl StoredReportIdentity {
    pub(super) fn belongs_to(&self, journal: JournalInstanceId) -> bool {
        self.journal == journal
    }

    /// Input, producer, configuration, catalogue incarnation and input witness the report is stored under.
    #[must_use]
    pub const fn key(&self) -> &CacheKey {
        &self.key
    }

    /// Digest of the stored report bytes.
    #[must_use]
    pub const fn content(&self) -> InputIdentity {
        self.content
    }

    /// Place of the stored row in the write order of the cache, which every write of other bytes advances.
    #[must_use]
    pub const fn written(&self) -> Sequence {
        self.written
    }
}
