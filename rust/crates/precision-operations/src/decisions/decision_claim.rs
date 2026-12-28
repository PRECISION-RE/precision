use precision_attribution::{DecisionOrigin, TrackedAttribution};
use precision_claims::{
    Claim, ClaimContent, ClaimDecision, Element, EvidenceClass, FactValue, Producer, ProducerName,
    ProducerVersion,
};

use super::decision_source;
use crate::OperationError;
use crate::constants::{PRODUCER_NAME, PRODUCER_VERSION};

/// Context-owned decision provenance with optional examined causal scope.
pub(crate) fn decision_claim(
    element: Element,
    value: FactValue,
    origin: DecisionOrigin,
    attribution: &TrackedAttribution,
    decision: Option<ClaimDecision>,
    bounds: &precision_resource_bounds::ResourceBounds,
) -> Result<Claim, OperationError> {
    let content = ClaimContent::builder()
        .bounds(bounds)
        .element(element)
        .value(value)
        .source(decision_source(origin))
        .producer(
            Producer::builder()
                .name(ProducerName::new(PRODUCER_NAME)?)
                .version(ProducerVersion::new(PRODUCER_VERSION)?)
                .build(),
        )
        .attribution(attribution.clone())
        .evidence(EvidenceClass::Exact)
        .maybe_decision(decision)
        .build()?;
    Ok(Claim::new(content))
}
