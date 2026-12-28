use crate::CacheKey;

use super::StaticCacheOutcome;

/// Exclusive disposition of an accepted hosted preparation.
#[derive(Debug)]
pub(crate) enum PreparedDisposition {
    /// Whole native bytes ready for publication after host acceptance.
    Publish { key: CacheKey, payload: Vec<u8> },
    /// Whole report already has a reuse or uncached outcome.
    Complete(StaticCacheOutcome),
}
