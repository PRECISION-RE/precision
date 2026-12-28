use crate::CacheWriteOutcome;
use precision_binary_model::InputIdentity;
use precision_reproducibility::UncachedReason;

use super::ProviderRole;

/// Observable persisted reuse outcome for an accepted native analysis snapshot.
#[derive(Debug)]
pub enum StaticCacheOutcome {
    /// Whole native report read at this invocation's coherent snapshot.
    Hit {
        /// Witness of the snapshot-derived inputs the reused report read.
        witness: InputIdentity,
    },
    /// Hosted preparation was accepted before journal publication was attempted.
    Published {
        /// Witness of the snapshot-derived inputs the published report read.
        witness: InputIdentity,
        /// Atomic journal admission outcome, including concurrent catalogue rebuilds.
        outcome: CacheWriteOutcome,
    },
    /// Analysis completed while this implementation role refused reproducibility.
    Uncached {
        /// Role lacking a complete immutable attestation.
        provider: ProviderRole,
        /// Exact reproducibility refusal.
        cause: UncachedReason,
    },
}
