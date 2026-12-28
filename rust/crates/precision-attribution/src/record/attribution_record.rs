use bon::Builder;
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

use super::decision_origin::DecisionOrigin;
use super::llm_participation::LlmParticipation;
use super::llm_presence_kind::LlmPresenceKind;
use crate::field::{AuthorName, ClientName, ModelName};

/// Complete attribution of one change: the surface, the author and the participation of an LLM.
///
/// Built with [`AttributionRecord::builder`]; the client and the author are required,
/// the LLM participation is set only when an LLM took part.
#[derive(
    Debug, Clone, PartialEq, Eq, Hash, Builder, Serialize, Deserialize, WireModel, WireSource,
)]
#[serde(deny_unknown_fields)]
#[wire(view = AttributionRecordView)]
#[wire_source(error = AttributionRecordSourceError, constructed, borrowed, buffered_error = AttributionRecordBufferedSourceError)]
pub struct AttributionRecord {
    client: ClientName,
    author: AuthorName,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    llm: Option<LlmParticipation>,
}

impl AttributionRecord {
    /// Surface that made the change.
    #[must_use]
    pub const fn client(&self) -> &ClientName {
        &self.client
    }

    /// User name of the author.
    #[must_use]
    pub const fn author(&self) -> &AuthorName {
        &self.author
    }

    /// Participation of an LLM, `None` when no LLM took part.
    #[must_use]
    pub const fn llm(&self) -> Option<&LlmParticipation> {
        self.llm.as_ref()
    }

    /// Whether an LLM took part, without the detail.
    #[must_use]
    pub const fn llm_presence(&self) -> LlmPresenceKind {
        LlmPresenceKind::from_participation(self.llm.is_some())
    }

    /// Model the client declared, `None` when no LLM took part or none was declared.
    #[must_use]
    pub fn model(&self) -> Option<&ModelName> {
        self.llm.as_ref().and_then(LlmParticipation::model)
    }

    /// Who made the decision; a human when no LLM took part.
    #[must_use]
    pub fn decision_origin(&self) -> DecisionOrigin {
        DecisionOrigin::from_participation(self.llm.as_ref().map(LlmParticipation::decision_origin))
    }
}

#[cfg(test)]
mod tests {
    use super::AttributionRecord;
    use crate::field::{AuthorName, ClientName, ModelName};
    use crate::record::{DecisionOrigin, LlmParticipation, LlmPresenceKind};

    fn human_record() -> AttributionRecord {
        AttributionRecord::builder()
            .client(ClientName::new("mcp").unwrap())
            .author(AuthorName::new("gglinnk").unwrap())
            .build()
    }

    fn llm_record() -> AttributionRecord {
        AttributionRecord::builder()
            .client(ClientName::new("mcp").unwrap())
            .author(AuthorName::new("gglinnk").unwrap())
            .llm(LlmParticipation::new(
                Some(ModelName::new("claude-sonnet-5-5").unwrap()),
                DecisionOrigin::Llm,
            ))
            .build()
    }

    #[test]
    fn the_builder_keeps_the_client_the_author_and_the_llm() {
        let record = llm_record();
        assert_eq!(record.client().as_str(), "mcp");
        assert_eq!(record.author().as_str(), "gglinnk");
        assert_eq!(record.llm_presence(), LlmPresenceKind::Present);
        assert_eq!(
            record.model().map(ModelName::as_str),
            Some("claude-sonnet-5-5")
        );
        assert_eq!(record.decision_origin(), DecisionOrigin::Llm);
    }

    #[test]
    fn a_record_without_an_llm_has_no_model_and_a_human_decision() {
        let record = human_record();
        assert_eq!(record.llm(), None);
        assert_eq!(record.llm_presence(), LlmPresenceKind::Absent);
        assert_eq!(record.model(), None);
        assert_eq!(record.decision_origin(), DecisionOrigin::Human);
    }

    #[test]
    fn serialises_the_llm_only_when_one_took_part() {
        assert_eq!(
            serde_json::to_string(&human_record()).unwrap(),
            r#"{"client":"mcp","author":"gglinnk"}"#
        );
        assert_eq!(
            serde_json::to_string(&llm_record()).unwrap(),
            r#"{"client":"mcp","author":"gglinnk","llm":{"model":"claude-sonnet-5-5","decision_origin":"llm"}}"#
        );
    }

    #[test]
    fn deserialises_what_it_serialised() {
        for record in [human_record(), llm_record()] {
            let json = serde_json::to_string(&record).unwrap();
            assert_eq!(
                serde_json::from_str::<AttributionRecord>(&json).unwrap(),
                record
            );
        }
    }

    #[test]
    fn deserialisation_refuses_an_unknown_field() {
        let json = r#"{"client":"mcp","author":"gglinnk","extra":1}"#;
        assert!(serde_json::from_str::<AttributionRecord>(json).is_err());
    }

    #[test]
    fn deserialisation_refuses_an_invalid_client_name() {
        let json = r#"{"client":"","author":"gglinnk"}"#;
        assert!(serde_json::from_str::<AttributionRecord>(json).is_err());
    }
}
