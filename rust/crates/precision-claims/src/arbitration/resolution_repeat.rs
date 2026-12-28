use std::collections::BTreeMap;

use precision_resource_bounds::ResourceBounds;

use crate::{ClaimContent, ClaimError, ConflictResolutionAction, Producer};

/// Whether `retained` is the same recorded action as `offered`, with only the producer version normalized.
///
/// An upgrade repeats an action under a new producer version, so the version is not compared.
///
/// # Errors
///
/// Claim content that cannot be rebuilt under the given bounds.
pub fn resolution_repeats(
    offered: &ConflictResolutionAction,
    retained: &ConflictResolutionAction,
    bounds: &ResourceBounds,
) -> Result<bool, ClaimError> {
    match (offered, retained) {
        (ConflictResolutionAction::Policy { .. }, ConflictResolutionAction::Policy { .. }) => {
            Ok(offered == retained)
        }
        (
            ConflictResolutionAction::Claims { claims: expected },
            ConflictResolutionAction::Claims { claims: originals },
        ) => {
            let Some(first) = expected.first() else {
                return Ok(false);
            };
            let version = first.content().producer().version();
            let expected: BTreeMap<_, _> = expected
                .iter()
                .map(|claim| (claim.id(), claim.status()))
                .collect();
            let mut normalized = BTreeMap::new();
            for claim in originals {
                let content = claim.content();
                let normalized_content = ClaimContent::builder()
                    .bounds(bounds)
                    .element(content.element())
                    .value(content.value().clone())
                    .source(content.source())
                    .producer(
                        Producer::builder()
                            .name(content.producer().name().clone())
                            .version(version.clone())
                            .build(),
                    )
                    .attribution(content.attribution().clone())
                    .evidence(content.evidence())
                    .maybe_anchor(content.anchor())
                    .maybe_detail(content.detail().cloned())
                    .dependencies(content.dependencies().to_vec())
                    .maybe_decision(content.decision().cloned())
                    .build()?;
                normalized.insert(normalized_content.id(), claim.status());
            }
            Ok(normalized.len() == originals.len() && normalized == expected)
        }
        (ConflictResolutionAction::Claims { .. }, ConflictResolutionAction::Policy { .. })
        | (ConflictResolutionAction::Policy { .. }, ConflictResolutionAction::Claims { .. }) => {
            Ok(false)
        }
    }
}
