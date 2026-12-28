//! The retention step of the canonical writers: a namespace the lowered per-namespace bounds no longer admit is held
//! outside current support by a cause that names the bound, and released once a bound admits it again.
//!
//! The step reads the header measure alone, so it holds out a namespace without loading one of its parts, and it keys
//! on the measure, never on the cause a namespace is pending for: a namespace pending for another cause is held as
//! well, and a stale bound cause is released whatever the current state of the rest of the catalogue.

use precision_claims::NamespaceId;
use precision_resource_bounds::ResourceBounds;

use super::{
    DerivedCatalog, NamespaceState, PendingCause, RetentionLimit, exceeded_limit, measure_in,
};

/// Holds out of current support every namespace whose header exceeds a per-namespace bound under `bounds`, and
/// releases to reconstruction every namespace held by a bound that now admits it.
///
/// `keep` names the namespace a publication is about to write, which is admitted on its own parts at write and
/// whose header this step must not judge. A namespace pending for a cycle, for drift or for a missing baseline keeps
/// that cause: each is a different obligation the bound must not erase.
pub(crate) fn hold_over_bound(
    catalog: &mut DerivedCatalog,
    bounds: &ResourceBounds,
    keep: Option<NamespaceId>,
) {
    for (namespace, held) in &mut catalog.namespaces {
        if Some(*namespace) == keep {
            continue;
        }
        let exceeded = exceeded_limit(held.header(), bounds);
        let current = held.state().clone();
        let next = match (&current, exceeded) {
            (NamespaceState::Current, Some(limit)) => Some(held_by(limit)),
            (NamespaceState::Pending { cause }, Some(limit)) => match cause {
                PendingCause::Cycle { .. }
                | PendingCause::Drift { .. }
                | PendingCause::BaselineUnavailable { .. } => None,
                PendingCause::RetentionBound { limit: held } if *held == limit => None,
                _ => Some(held_by(limit)),
            },
            (
                NamespaceState::Pending {
                    cause: PendingCause::RetentionBound { .. },
                },
                None,
            ) => Some(NamespaceState::Pending {
                cause: PendingCause::ReconstructionRequired,
            }),
            _ => None,
        };
        let Some(next) = next else {
            continue;
        };
        match (&next, &current) {
            (
                NamespaceState::Pending {
                    cause: PendingCause::RetentionBound { limit },
                },
                _,
            ) => {
                tracing::warn!(
                    ?namespace,
                    %limit,
                    limit_value = bounds.limit(limit.bound()),
                    measure = measure_in(held.header(), *limit),
                    "retained namespace exceeds a lowered bound and is held outside current support"
                );
            }
            (
                _,
                NamespaceState::Pending {
                    cause: PendingCause::RetentionBound { limit },
                },
            ) => {
                tracing::info!(
                    ?namespace,
                    %limit,
                    limit_value = bounds.limit(limit.bound()),
                    measure = measure_in(held.header(), *limit),
                    "retained namespace fits the bounds again and awaits reconstruction"
                );
            }
            _ => {}
        }
        held.set_state(next);
    }
}

/// The state of a namespace held by `limit`.
const fn held_by(limit: RetentionLimit) -> NamespaceState {
    NamespaceState::Pending {
        cause: PendingCause::RetentionBound { limit },
    }
}
