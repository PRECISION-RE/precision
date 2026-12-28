use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

use super::decision_origin::DecisionOrigin;
use crate::field::ModelName;

/// Participation of an LLM in a change.
///
/// A change with no LLM has no participation at all, so a model or an LLM decision
/// without an LLM cannot be built.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, WireModel, WireSource)]
#[serde(deny_unknown_fields)]
#[wire(view = LlmParticipationView)]
#[wire_source(error = LlmParticipationSourceError, constructed, borrowed, buffered_error = LlmParticipationBufferedSourceError)]
pub struct LlmParticipation {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<ModelName>,
    decision_origin: DecisionOrigin,
}

impl LlmParticipation {
    /// Participation of an LLM whose model the client declared, or `None` when it declared none.
    #[must_use]
    pub const fn new(model: Option<ModelName>, decision_origin: DecisionOrigin) -> Self {
        Self {
            model,
            decision_origin,
        }
    }

    /// Model the client declared, stored as declared and never verified.
    #[must_use]
    pub const fn model(&self) -> Option<&ModelName> {
        self.model.as_ref()
    }

    /// Who made the decision behind the change.
    #[must_use]
    pub const fn decision_origin(&self) -> DecisionOrigin {
        self.decision_origin
    }
}

#[cfg(test)]
mod tests {
    use super::{DecisionOrigin, LlmParticipation};
    use crate::field::ModelName;

    fn declared_model() -> ModelName {
        ModelName::new("model-test").unwrap()
    }

    #[test]
    fn keeps_the_declared_model_and_the_decision_origin() {
        let participation = LlmParticipation::new(Some(declared_model()), DecisionOrigin::Llm);
        assert_eq!(participation.model(), Some(&declared_model()));
        assert_eq!(participation.decision_origin(), DecisionOrigin::Llm);
    }

    #[test]
    fn may_leave_the_model_undeclared() {
        let participation = LlmParticipation::new(None, DecisionOrigin::Human);
        assert_eq!(participation.model(), None);
    }

    #[test]
    fn serialises_the_model_only_when_declared() {
        let declared = LlmParticipation::new(Some(declared_model()), DecisionOrigin::Llm);
        let undeclared = LlmParticipation::new(None, DecisionOrigin::Human);
        assert_eq!(
            serde_json::to_string(&declared).unwrap(),
            r#"{"model":"model-test","decision_origin":"llm"}"#
        );
        assert_eq!(
            serde_json::to_string(&undeclared).unwrap(),
            r#"{"decision_origin":"human"}"#
        );
    }

    #[test]
    fn deserialisation_refuses_an_unknown_field() {
        let json = r#"{"decision_origin":"human","extra":1}"#;
        assert!(serde_json::from_str::<LlmParticipation>(json).is_err());
    }
}
