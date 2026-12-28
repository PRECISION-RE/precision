use bon::Builder;
use precision_attribution::TrackedAttribution;
use serde::{Deserialize, Serialize};

use super::{SourceActivation, SourceSelector};

/// Retained human activation decision over an exact source selector.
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
#[wire(view = SourceActivationOverrideView)]
pub struct SourceActivationOverride {
    selector: SourceSelector,
    activation: SourceActivation,
    decided_by: TrackedAttribution,
}

impl SourceActivationOverride {
    /// Source assertions addressed by the decision.
    #[must_use]
    pub const fn selector(&self) -> &SourceSelector {
        &self.selector
    }

    /// Activation the matching source assertions receive.
    #[must_use]
    pub const fn activation(&self) -> SourceActivation {
        self.activation
    }

    /// Original tracked human decider.
    #[must_use]
    pub const fn decided_by(&self) -> &TrackedAttribution {
        &self.decided_by
    }
}

#[cfg(test)]
mod tests {
    use super::{SourceActivation, SourceActivationOverride, SourceSelector};
    use crate::SourceClass;
    use precision_attribution::{AttributionRecord, AuthorName, ClientName, TrackingLevel};

    #[test]
    fn decisions_preserve_every_tracking_level_without_inventing_identity() {
        let who = AttributionRecord::builder()
            .client(ClientName::new("mcp").unwrap())
            .author(AuthorName::new("reviewer").unwrap())
            .build();
        for level in [
            TrackingLevel::Complete,
            TrackingLevel::Reduced,
            TrackingLevel::Minimal,
        ] {
            let selector = SourceSelector::builder()
                .source(SourceClass::ForeignImport)
                .build();
            let entry = SourceActivationOverride::builder()
                .selector(selector.clone())
                .activation(SourceActivation::Disabled)
                .decided_by(level.project(&who))
                .build();
            assert_eq!(entry.selector(), &selector);
            assert_eq!(entry.activation(), SourceActivation::Disabled);
            assert_eq!(entry.decided_by(), &level.project(&who));
            assert_eq!(
                serde_json::from_value::<SourceActivationOverride>(
                    serde_json::to_value(&entry).unwrap()
                )
                .unwrap(),
                entry
            );
            let mut invalid = serde_json::to_value(&entry).unwrap();
            invalid["producer"] = serde_json::json!("forged");
            assert!(serde_json::from_value::<SourceActivationOverride>(invalid).is_err());
        }
    }
}
