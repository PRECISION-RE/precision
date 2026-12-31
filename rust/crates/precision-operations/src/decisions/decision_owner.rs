use precision_attribution::{DecisionOrigin, TrackedAttribution};
use precision_claims::{ClaimOwner, ProducerName};

use super::decision_source;
use crate::OperationError;
use crate::constants::PRODUCER_NAME;

/// Owner of the decisions made from `origin` under `attribution`, the one a retraction or a revert answers to.
pub(crate) fn decision_owner(
    origin: DecisionOrigin,
    attribution: TrackedAttribution,
) -> Result<ClaimOwner, OperationError> {
    Ok(ClaimOwner::builder()
        .source(decision_source(origin))
        .producer(ProducerName::new(PRODUCER_NAME)?)
        .attribution(attribution)
        .build())
}
