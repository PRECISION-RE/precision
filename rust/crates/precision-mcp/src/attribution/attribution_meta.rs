use precision_attribution::{
    AttributionRecord, AuthorName, ClientName, DecisionOrigin, LlmParticipation, ModelName,
};
use precision_bounded_text::TextValueError;
use rmcp::model::JsonObject;
use serde_json::Value;

use super::error::AttributionMetaError;
use crate::constants::{
    ATTRIBUTION_META_KEY, AUTHOR_MEMBER, CLIENT_MEMBER, DECISION_ORIGIN_HUMAN, DECISION_ORIGIN_LLM,
    DECISION_ORIGIN_MEMBER, MODEL_MEMBER,
};

/// The attribution of a call: the one the server was started with, changed by what the request states.
///
/// A client that serves several authors, or a model that changes between calls, states the difference under the
/// `_meta` key [`ATTRIBUTION_META_KEY`]; the members it leaves out keep their value.
#[derive(Debug, Clone, Copy)]
pub struct AttributionMeta;

impl AttributionMeta {
    /// The attribution of the call whose `_meta` is `meta`, on top of `defaults`.
    ///
    /// # Errors
    ///
    /// [`AttributionMetaError`] when the key is not an object, a member is not text or is refused, or the decision
    /// origin is unknown.
    pub fn resolve(
        defaults: &AttributionRecord,
        meta: &JsonObject,
    ) -> Result<AttributionRecord, AttributionMetaError> {
        let Some(stated) = meta.get(ATTRIBUTION_META_KEY) else {
            return Ok(defaults.clone());
        };
        let Value::Object(stated) = stated else {
            return Err(AttributionMetaError::NotAnObject {
                key: ATTRIBUTION_META_KEY,
            });
        };
        let client = match Self::text(stated, CLIENT_MEMBER)? {
            Some(text) => {
                ClientName::new(text).map_err(|error| Self::refused(CLIENT_MEMBER, error))?
            }
            None => defaults.client().clone(),
        };
        let author = match Self::text(stated, AUTHOR_MEMBER)? {
            Some(text) => {
                AuthorName::new(text).map_err(|error| Self::refused(AUTHOR_MEMBER, error))?
            }
            None => defaults.author().clone(),
        };
        let model = match Self::text(stated, MODEL_MEMBER)? {
            Some(text) => {
                Some(ModelName::new(text).map_err(|error| Self::refused(MODEL_MEMBER, error))?)
            }
            None => defaults.model().cloned(),
        };
        let origin = match Self::text(stated, DECISION_ORIGIN_MEMBER)? {
            Some(DECISION_ORIGIN_HUMAN) => DecisionOrigin::Human,
            Some(DECISION_ORIGIN_LLM) => DecisionOrigin::Llm,
            Some(other) => {
                return Err(AttributionMetaError::UnknownOrigin {
                    value: other.to_owned(),
                });
            }
            None => defaults.decision_origin(),
        };
        let record = AttributionRecord::builder().client(client).author(author);
        Ok(match (model, origin) {
            (None, DecisionOrigin::Human) => record.build(),
            (model, origin) => record.llm(LlmParticipation::new(model, origin)).build(),
        })
    }

    fn text<'a>(
        stated: &'a JsonObject,
        member: &'static str,
    ) -> Result<Option<&'a str>, AttributionMetaError> {
        stated
            .get(member)
            .map(|value| {
                value
                    .as_str()
                    .ok_or(AttributionMetaError::NotText { member })
            })
            .transpose()
    }

    fn refused(member: &'static str, source: TextValueError) -> AttributionMetaError {
        AttributionMetaError::Refused { member, source }
    }
}
