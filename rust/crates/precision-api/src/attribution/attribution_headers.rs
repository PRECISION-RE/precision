use connectrpc::{ConnectError, ErrorCode};
use http::{HeaderMap, HeaderName, HeaderValue};
use precision_attribution::{
    AttributionRecord, AuthorName, ClientName, DecisionOrigin, LlmParticipation, ModelName,
};

use crate::constants::{
    AUTHOR_HEADER, CLIENT_HEADER, DECISION_ORIGIN_HEADER, DECISION_ORIGIN_HUMAN,
    DECISION_ORIGIN_LLM, MODEL_HEADER,
};

/// The attribution of a request, as the headers of the request carry it.
///
/// A client states who it is, who it acts for, which model took part and who took the decision in headers, so
/// every transport carries the same attribution. The operations that change the project refuse a request that
/// states no client or no author.
#[derive(Debug, Clone, Copy)]
pub struct AttributionHeaders;

impl AttributionHeaders {
    /// The attribution record the headers state.
    ///
    /// # Errors
    ///
    /// An `invalid_argument` error naming the header when the client or the author is missing or refused, when a
    /// model is refused, or when the decision origin is neither `human` nor `llm`.
    pub fn read(headers: &HeaderMap) -> Result<AttributionRecord, ConnectError> {
        let client = ClientName::new(Self::required(headers, CLIENT_HEADER)?)
            .map_err(|error| refused(CLIENT_HEADER, &error))?;
        let author = AuthorName::new(Self::required(headers, AUTHOR_HEADER)?)
            .map_err(|error| refused(AUTHOR_HEADER, &error))?;
        let model = Self::optional(headers, MODEL_HEADER)?
            .map(|text| ModelName::new(text).map_err(|error| refused(MODEL_HEADER, &error)))
            .transpose()?;
        let origin = match Self::optional(headers, DECISION_ORIGIN_HEADER)? {
            None | Some(DECISION_ORIGIN_HUMAN) => DecisionOrigin::Human,
            Some(DECISION_ORIGIN_LLM) => DecisionOrigin::Llm,
            Some(other) => {
                return Err(ConnectError::new(
                    ErrorCode::InvalidArgument,
                    format!(
                        "the header {DECISION_ORIGIN_HEADER} is {other:?}, not {DECISION_ORIGIN_HUMAN} or {DECISION_ORIGIN_LLM}"
                    ),
                ));
            }
        };
        let record = AttributionRecord::builder().client(client).author(author);
        Ok(match (model, origin) {
            (None, DecisionOrigin::Human) => record.build(),
            (model, origin) => record.llm(LlmParticipation::new(model, origin)).build(),
        })
    }

    /// The headers that state `record`, for a client to send.
    ///
    /// # Errors
    ///
    /// The error of the HTTP library when a value is not a header value.
    pub fn write(
        record: &AttributionRecord,
    ) -> Result<Vec<(HeaderName, HeaderValue)>, http::Error> {
        let mut headers = vec![
            (
                HeaderName::from_static(CLIENT_HEADER),
                HeaderValue::from_str(record.client().as_str())?,
            ),
            (
                HeaderName::from_static(AUTHOR_HEADER),
                HeaderValue::from_str(record.author().as_str())?,
            ),
        ];
        if let Some(model) = record.model() {
            headers.push((
                HeaderName::from_static(MODEL_HEADER),
                HeaderValue::from_str(model.as_str())?,
            ));
        }
        if record.llm().is_some() {
            headers.push((
                HeaderName::from_static(DECISION_ORIGIN_HEADER),
                HeaderValue::from_static(match record.decision_origin() {
                    DecisionOrigin::Human => DECISION_ORIGIN_HUMAN,
                    DecisionOrigin::Llm => DECISION_ORIGIN_LLM,
                }),
            ));
        }
        Ok(headers)
    }

    fn required<'a>(headers: &'a HeaderMap, name: &str) -> Result<&'a str, ConnectError> {
        Self::optional(headers, name)?.ok_or_else(|| {
            ConnectError::new(
                ErrorCode::InvalidArgument,
                format!("the request states no {name}, which a change of the project records"),
            )
        })
    }

    fn optional<'a>(headers: &'a HeaderMap, name: &str) -> Result<Option<&'a str>, ConnectError> {
        headers
            .get(name)
            .map(|value| {
                value.to_str().map_err(|_not_text| {
                    ConnectError::new(
                        ErrorCode::InvalidArgument,
                        format!("the header {name} is not text"),
                    )
                })
            })
            .transpose()
    }
}

fn refused(header: &str, error: &dyn std::fmt::Display) -> ConnectError {
    ConnectError::new(
        ErrorCode::InvalidArgument,
        format!("the header {header} is refused: {error}"),
    )
}

#[cfg(test)]
mod tests {
    use http::{HeaderMap, HeaderValue};
    use precision_attribution::{DecisionOrigin, ModelName};

    use super::AttributionHeaders;

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.insert(*name, HeaderValue::from_str(value).unwrap());
        }
        map
    }

    #[test]
    fn a_client_and_an_author_state_a_human_record_without_a_model() {
        let record = AttributionHeaders::read(&headers(&[
            ("precision-client", "cli"),
            ("precision-author", "alice"),
        ]))
        .unwrap();

        assert_eq!(record.client().as_str(), "cli");
        assert_eq!(record.author().as_str(), "alice");
        assert!(record.llm().is_none());
        assert_eq!(record.decision_origin(), DecisionOrigin::Human);
    }

    #[test]
    fn a_model_and_an_origin_state_the_participation_of_a_language_model() {
        let record = AttributionHeaders::read(&headers(&[
            ("precision-client", "mcp"),
            ("precision-author", "bob"),
            ("precision-model", "model-test"),
            ("precision-decision-origin", "llm"),
        ]))
        .unwrap();

        assert_eq!(record.model().map(ModelName::as_str), Some("model-test"));
        assert_eq!(record.decision_origin(), DecisionOrigin::Llm);
    }

    #[test]
    fn a_model_beside_a_human_decision_keeps_the_human_origin() {
        let record = AttributionHeaders::read(&headers(&[
            ("precision-client", "mcp"),
            ("precision-author", "bob"),
            ("precision-model", "model-test"),
        ]))
        .unwrap();

        assert!(record.llm().is_some());
        assert_eq!(record.decision_origin(), DecisionOrigin::Human);
    }

    #[test]
    fn a_missing_client_a_missing_author_and_an_unknown_origin_are_refused() {
        for pairs in [
            vec![("precision-author", "alice")],
            vec![("precision-client", "cli")],
            vec![
                ("precision-client", "cli"),
                ("precision-author", "alice"),
                ("precision-decision-origin", "robot"),
            ],
            vec![("precision-client", ""), ("precision-author", "alice")],
        ] {
            let error = AttributionHeaders::read(&headers(&pairs)).unwrap_err();
            assert_eq!(
                error.code,
                connectrpc::ErrorCode::InvalidArgument,
                "{pairs:?}"
            );
        }
    }

    #[test]
    fn what_a_client_writes_is_what_the_server_reads() {
        let sent = AttributionHeaders::read(&headers(&[
            ("precision-client", "mcp"),
            ("precision-author", "bob"),
            ("precision-model", "model-test"),
            ("precision-decision-origin", "llm"),
        ]))
        .unwrap();
        let mut map = HeaderMap::new();
        for (name, value) in AttributionHeaders::write(&sent).unwrap() {
            map.insert(name, value);
        }

        assert_eq!(AttributionHeaders::read(&map).unwrap(), sent);
    }
}
