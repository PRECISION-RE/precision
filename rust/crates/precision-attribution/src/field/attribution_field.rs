use std::fmt;

use serde::{Deserialize, Serialize};

/// One field an attribution record can carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AttributionField {
    /// Surface that made the change.
    Client,
    /// User name of the author.
    Author,
    /// Whether an LLM took part.
    LlmPresence,
    /// Model the client declared for the LLM.
    Model,
    /// Whether a human or the LLM made the decision.
    DecisionOrigin,
}

impl AttributionField {
    /// Kebab-case name of the field, stable across releases.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Client => "client",
            Self::Author => "author",
            Self::LlmPresence => "llm-presence",
            Self::Model => "model",
            Self::DecisionOrigin => "decision-origin",
        }
    }
}

impl fmt::Display for AttributionField {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::AttributionField;

    #[test]
    fn the_name_of_each_field_matches_its_serialised_form() {
        for field in [
            AttributionField::Client,
            AttributionField::Author,
            AttributionField::LlmPresence,
            AttributionField::Model,
            AttributionField::DecisionOrigin,
        ] {
            let json = serde_json::to_string(&field).unwrap();
            assert_eq!(json, format!("\"{}\"", field.name()));
        }
    }
}
