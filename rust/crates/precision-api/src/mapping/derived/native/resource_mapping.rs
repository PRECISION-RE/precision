use precision_contract::precision::analysis::v1 as wire;
use precision_resource_bounds::{ResourceBound, ResourceLimit, RunAttestation};

#[cfg(test)]
mod tests;

/// Shared resource evidence projection in original configured units.
pub(super) struct NativeResourceMapping;

impl NativeResourceMapping {
    pub(super) fn limit(bound: ResourceBound, limit: ResourceLimit) -> wire::NativeResourceLimit {
        wire::NativeResourceLimit {
            name: bound.name().to_owned(),
            unit: bound.unit().name().to_owned(),
            limit: limit.value(),
            ..Default::default()
        }
    }

    pub(super) fn attestation(attestation: &RunAttestation) -> wire::NativeRunAttestation {
        wire::NativeRunAttestation {
            bounds: attestation
                .iter()
                .map(|(bound, limit)| Self::limit(bound, limit))
                .collect(),
            ..Default::default()
        }
    }
}
