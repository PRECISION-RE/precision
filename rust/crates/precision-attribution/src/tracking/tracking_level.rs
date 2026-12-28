use std::fmt;

use serde::{Deserialize, Serialize};

use super::constants::{COMPLETE_FIELDS, MINIMAL_FIELDS, REDUCED_FIELDS};
use super::minimal_attribution::MinimalAttribution;
use super::reduced_attribution::ReducedAttribution;
use super::tracked_attribution::TrackedAttribution;
use crate::field::AttributionField;
use crate::record::AttributionRecord;

/// How much of an attribution record is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackingLevel {
    /// Every field: client, author, LLM presence, model and decision origin.
    #[default]
    Complete,
    /// The client and who made the decision, a human or the LLM.
    Reduced,
    /// The client only.
    Minimal,
}

impl TrackingLevel {
    /// Every level, from the most to the least detailed.
    pub const ALL: [Self; 3] = [Self::Complete, Self::Reduced, Self::Minimal];

    /// Snake-case name of the level, stable across releases.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Complete => "complete",
            Self::Reduced => "reduced",
            Self::Minimal => "minimal",
        }
    }

    /// Fields the level can keep, in the order they are recorded.
    ///
    /// The model is kept only when the client declared one.
    #[must_use]
    pub const fn retained_fields(self) -> &'static [AttributionField] {
        match self {
            Self::Complete => &COMPLETE_FIELDS,
            Self::Reduced => &REDUCED_FIELDS,
            Self::Minimal => &MINIMAL_FIELDS,
        }
    }

    /// `record` reduced to what the level keeps.
    #[must_use]
    pub fn project(self, record: &AttributionRecord) -> TrackedAttribution {
        match self {
            Self::Complete => TrackedAttribution::Complete(record.clone()),
            Self::Reduced => TrackedAttribution::Reduced(ReducedAttribution::new(
                record.client().clone(),
                record.decision_origin(),
            )),
            Self::Minimal => {
                TrackedAttribution::Minimal(MinimalAttribution::new(record.client().clone()))
            }
        }
    }
}

impl fmt::Display for TrackingLevel {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::{AttributionField, TrackingLevel};

    #[test]
    fn the_default_level_is_complete() {
        assert_eq!(TrackingLevel::default(), TrackingLevel::Complete);
    }

    #[test]
    fn the_complete_level_keeps_client_author_llm_presence_model_and_decision_origin() {
        assert_eq!(
            TrackingLevel::Complete.retained_fields(),
            [
                AttributionField::Client,
                AttributionField::Author,
                AttributionField::LlmPresence,
                AttributionField::Model,
                AttributionField::DecisionOrigin,
            ]
        );
    }

    #[test]
    fn the_reduced_level_keeps_the_client_and_the_decision_origin() {
        assert_eq!(
            TrackingLevel::Reduced.retained_fields(),
            [AttributionField::Client, AttributionField::DecisionOrigin]
        );
    }

    #[test]
    fn the_minimal_level_keeps_the_client_only() {
        assert_eq!(
            TrackingLevel::Minimal.retained_fields(),
            [AttributionField::Client]
        );
    }

    #[test]
    fn the_name_of_each_level_matches_its_serialised_form() {
        for level in TrackingLevel::ALL {
            let json = serde_json::to_string(&level).unwrap();
            assert_eq!(json, format!("\"{}\"", level.name()));
        }
    }
}
