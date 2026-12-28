use std::fmt;

use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Who made the decision behind a change.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, WireModel, WireSource,
)]
#[serde(rename_all = "snake_case")]
#[wire(view = DecisionOriginView)]
#[wire_source(error = DecisionOriginSourceError, constructed, buffered_error = DecisionOriginBufferedSourceError)]
pub enum DecisionOrigin {
    /// A human made the decision.
    Human,
    /// The LLM made the decision.
    Llm,
}

impl DecisionOrigin {
    /// Declared participation origin, with a human origin when no LLM participated.
    #[must_use]
    pub const fn from_participation(origin: Option<Self>) -> Self {
        match origin {
            Some(origin) => origin,
            None => Self::Human,
        }
    }

    /// Snake-case name of the origin, stable across releases.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Human => "human",
            Self::Llm => "llm",
        }
    }
}

impl fmt::Display for DecisionOrigin {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::DecisionOrigin;

    #[test]
    fn the_name_of_each_origin_matches_its_serialised_form() {
        for origin in [DecisionOrigin::Human, DecisionOrigin::Llm] {
            let json = serde_json::to_string(&origin).unwrap();
            assert_eq!(json, format!("\"{}\"", origin.name()));
        }
    }

    #[test]
    fn missing_participation_is_human_and_declared_origins_are_unchanged() {
        assert_eq!(
            DecisionOrigin::from_participation(None),
            DecisionOrigin::Human
        );
        for origin in [DecisionOrigin::Human, DecisionOrigin::Llm] {
            assert_eq!(DecisionOrigin::from_participation(Some(origin)), origin);
        }
    }
}
