use bon::Builder;
use precision_attribution::TrackedAttribution;
use serde::{Deserialize, Serialize};

use super::kind_policy::KindPolicy;
use super::override_target::OverrideTarget;

/// A policy replacing the default one for a kind or for one fact slot, decided by a human.
///
/// Built with [`PolicyOverride::builder`].
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    Hash,
    Builder,
    Serialize,
    Deserialize,
    precision_wire_model_derive::WireModel,
)]
#[serde(deny_unknown_fields)]
#[wire(view = PolicyOverrideView)]
pub struct PolicyOverride {
    target: OverrideTarget,
    policy: KindPolicy,
    decided_by: TrackedAttribution,
}

impl PolicyOverride {
    /// What the override applies to.
    #[must_use]
    pub const fn target(&self) -> &OverrideTarget {
        &self.target
    }

    /// Policy the override puts in force.
    #[must_use]
    pub const fn policy(&self) -> &KindPolicy {
        &self.policy
    }

    /// Attribution of the decision that put the override in force.
    #[must_use]
    pub const fn decided_by(&self) -> &TrackedAttribution {
        &self.decided_by
    }
}
