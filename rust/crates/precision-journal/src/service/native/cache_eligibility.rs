use crate::CacheKey;

use super::ProviderAttestationError;

#[derive(Debug)]
pub(super) enum CacheEligibility {
    Key(Box<CacheKey>),
    Uncached(ProviderAttestationError),
}
