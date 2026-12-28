use precision_attribution::TrackedAttribution;

use super::ClaimContent;
use crate::{ProducerName, SourceClass};

/// Stable producer and recorded decision identity, independent of producer version.
#[derive(Debug, Clone, PartialEq, Eq, bon::Builder)]
pub struct ClaimOwner {
    source: SourceClass,
    producer: ProducerName,
    attribution: TrackedAttribution,
}

impl ClaimOwner {
    /// Recorded owner of the assertion.
    #[must_use]
    pub fn of(content: &ClaimContent) -> Self {
        Self {
            source: content.source(),
            producer: content.producer().name().clone(),
            attribution: content.attribution().clone(),
        }
    }

    /// Whether the assertion has this source, stable producer and tracked attribution.
    #[must_use]
    pub fn owns(&self, content: &ClaimContent) -> bool {
        self.source == content.source()
            && &self.producer == content.producer().name()
            && &self.attribution == content.attribution()
    }
}
