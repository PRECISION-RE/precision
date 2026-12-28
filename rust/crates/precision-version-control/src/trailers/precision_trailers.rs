use bon::Builder;
use precision_attribution::AttributionField;

use crate::checkpoint::{CheckpointRequest, JournalSpan};
use crate::constants::{
    TRAILER_CLIENT, TRAILER_DECISION_ORIGIN, TRAILER_EVALUATED, TRAILER_FORMAT,
    TRAILER_JOURNAL_RANGE, TRAILER_LLM_PRESENCE, TRAILER_MODEL, TRAILER_PREFIX, TRAILER_SEPARATOR,
};
use crate::error::VersionControlError;
use crate::revision::RevisionId;

/// The Precision trailers of a checkpoint commit message, written from a request and read back from a message.
///
/// Attribution follows its tracking level; journal range and format are always written.
/// A supplied evaluated revision is written independently of attribution tracking.
#[derive(Debug, Clone, PartialEq, Eq, Default, Builder)]
pub struct PrecisionTrailers {
    client: Option<String>,
    llm_presence: Option<String>,
    model: Option<String>,
    decision_origin: Option<String>,
    journal_span: Option<JournalSpan>,
    format: Option<String>,
    evaluated_revision: Option<RevisionId>,
}

impl PrecisionTrailers {
    /// The trailers `request` asks for.
    #[must_use]
    pub fn of_request(request: &CheckpointRequest) -> Self {
        let mut trailers = Self {
            journal_span: Some(request.span()),
            format: Some(request.format().to_owned()),
            evaluated_revision: request.evaluated_revision().cloned(),
            ..Self::default()
        };
        for entry in request.attribution().entries() {
            let value = Some(entry.value().to_owned());
            match entry.field() {
                AttributionField::Client => trailers.client = value,
                AttributionField::Author => {}
                AttributionField::LlmPresence => trailers.llm_presence = value,
                AttributionField::Model => trailers.model = value,
                AttributionField::DecisionOrigin => trailers.decision_origin = value,
            }
        }
        trailers
    }

    /// The Precision trailers in the last paragraph of the commit message `message`.
    ///
    /// # Errors
    ///
    /// [`VersionControlError::MalformedJournalRange`] when the journal-range trailer is invalid.
    /// [`VersionControlError::MalformedEvaluatedRevision`] when the evaluation revision is invalid.
    /// A malformed checkpoint trailer is never classified as a foreign commit.
    pub fn of_message(message: &str) -> Result<Self, VersionControlError> {
        let mut trailers = Self::default();
        let last_paragraph: Vec<_> = message
            .trim_end()
            .lines()
            .rev()
            .take_while(|line| !line.trim().is_empty())
            .collect();
        for line in last_paragraph.into_iter().rev() {
            let Some((key, value)) = line.split_once(TRAILER_SEPARATOR.trim_end()) else {
                continue;
            };
            let value = value.trim().to_owned();
            if !key.starts_with(TRAILER_PREFIX) {
                continue;
            }
            match key {
                TRAILER_CLIENT => trailers.client = Some(value),
                TRAILER_LLM_PRESENCE => trailers.llm_presence = Some(value),
                TRAILER_MODEL => trailers.model = Some(value),
                TRAILER_DECISION_ORIGIN => trailers.decision_origin = Some(value),
                TRAILER_JOURNAL_RANGE => {
                    let span = value.parse().map_err(|source| {
                        VersionControlError::MalformedJournalRange {
                            text: value.clone(),
                            source,
                        }
                    })?;
                    trailers.journal_span = Some(span);
                }
                TRAILER_FORMAT => trailers.format = Some(value),
                TRAILER_EVALUATED => {
                    let revision = RevisionId::new(value.clone()).map_err(|source| {
                        VersionControlError::MalformedEvaluatedRevision {
                            text: value,
                            source,
                        }
                    })?;
                    trailers.evaluated_revision = Some(revision);
                }
                _ => {}
            }
        }
        Ok(trailers)
    }

    /// The trailers as lines of a commit message, one per line, in a fixed order.
    #[must_use]
    pub fn render(&self) -> String {
        let span = self.journal_span.map(|span| span.to_string());
        let evaluated = self.evaluated_revision.as_ref().map(ToString::to_string);
        let pairs = [
            (TRAILER_CLIENT, self.client.as_deref()),
            (TRAILER_LLM_PRESENCE, self.llm_presence.as_deref()),
            (TRAILER_MODEL, self.model.as_deref()),
            (TRAILER_DECISION_ORIGIN, self.decision_origin.as_deref()),
            (TRAILER_JOURNAL_RANGE, span.as_deref()),
            (TRAILER_FORMAT, self.format.as_deref()),
            (TRAILER_EVALUATED, evaluated.as_deref()),
        ];
        pairs
            .into_iter()
            .filter_map(|(key, value)| {
                value.map(|value| format!("{key}{TRAILER_SEPARATOR}{value}"))
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The whole message of a checkpoint commit: the summary, an empty line and the trailers.
    #[must_use]
    pub fn message_of(request: &CheckpointRequest) -> String {
        format!(
            "{}\n\n{}\n",
            request.summary(),
            Self::of_request(request).render()
        )
    }

    /// Surface that made the changes.
    #[must_use]
    pub fn client(&self) -> Option<&str> {
        self.client.as_deref()
    }

    /// Whether an LLM took part, `present` or `absent`.
    #[must_use]
    pub fn llm_presence(&self) -> Option<&str> {
        self.llm_presence.as_deref()
    }

    /// Model the client declared.
    #[must_use]
    pub fn model(&self) -> Option<&str> {
        self.model.as_deref()
    }

    /// Whether a human or the LLM made the decisions.
    #[must_use]
    pub fn decision_origin(&self) -> Option<&str> {
        self.decision_origin.as_deref()
    }

    /// Journal entries the checkpoint covers.
    #[must_use]
    pub const fn journal_span(&self) -> Option<JournalSpan> {
        self.journal_span
    }

    /// Version of the project format.
    #[must_use]
    pub fn format(&self) -> Option<&str> {
        self.format.as_deref()
    }

    /// Full evaluated revision asserted by the commit, independently of its actual parentage.
    #[must_use]
    pub const fn evaluated_revision(&self) -> Option<&RevisionId> {
        self.evaluated_revision.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use precision_attribution::{
        AttributionRecord, AuthorName, ClientName, DecisionOrigin, LlmParticipation, ModelName,
        TrackingLevel,
    };

    use super::PrecisionTrailers;
    use crate::checkpoint::{CheckpointRequest, JournalSpan};
    use crate::error::VersionControlError;
    use crate::{RevisionId, RevisionIdError};

    fn request(level: TrackingLevel) -> CheckpointRequest {
        let record = AttributionRecord::builder()
            .client(ClientName::new("mcp").unwrap())
            .author(AuthorName::new("operator").unwrap())
            .llm(LlmParticipation::new(
                Some(ModelName::new("model-test").unwrap()),
                DecisionOrigin::Llm,
            ))
            .build();
        CheckpointRequest::builder()
            .attribution(level.project(&record))
            .span(JournalSpan::new(4, 9))
            .format("1.2.3")
            .summary("checkpoint")
            .files(Vec::new())
            .build()
    }

    #[test]
    fn the_complete_level_writes_every_field_but_the_author_which_is_the_git_author() {
        let message = PrecisionTrailers::message_of(&request(TrackingLevel::Complete));
        assert_eq!(
            message,
            "checkpoint\n\nPrecision-Client: mcp\nPrecision-Llm-Presence: present\n\
             Precision-Model: model-test\nPrecision-Decision-Origin: llm\n\
             Precision-Journal-Range: 4-9\nPrecision-Format: 1.2.3\n"
        );
    }

    #[test]
    fn the_reduced_level_writes_the_client_and_the_decision_origin_only() {
        let message = PrecisionTrailers::message_of(&request(TrackingLevel::Reduced));
        assert_eq!(
            message,
            "checkpoint\n\nPrecision-Client: mcp\nPrecision-Decision-Origin: llm\n\
             Precision-Journal-Range: 4-9\nPrecision-Format: 1.2.3\n"
        );
        assert!(!message.contains("operator") && !message.contains("model-test"));
    }

    #[test]
    fn the_minimal_level_writes_the_client_only() {
        let message = PrecisionTrailers::message_of(&request(TrackingLevel::Minimal));
        assert_eq!(
            message,
            "checkpoint\n\nPrecision-Client: mcp\nPrecision-Journal-Range: 4-9\n\
             Precision-Format: 1.2.3\n"
        );
    }

    #[test]
    fn a_message_is_read_back_into_the_trailers_it_was_written_from() {
        for level in TrackingLevel::ALL {
            let request = request(level);
            let message = PrecisionTrailers::message_of(&request);
            assert_eq!(
                PrecisionTrailers::of_message(&message).unwrap(),
                PrecisionTrailers::of_request(&request),
                "{level}"
            );
        }
    }

    #[test]
    fn only_the_last_paragraph_and_only_precision_keys_count() {
        let message = "summary\n\nPrecision-Client: in the body\n\nSigned-off-by: someone\n\
                       Precision-Client: gui\nPrecision-Unknown: ignored\nnot a trailer\n";
        let trailers = PrecisionTrailers::of_message(message).unwrap();
        assert_eq!(trailers.client(), Some("gui"));
        assert_eq!(trailers.format(), None);
        assert_eq!(trailers.journal_span(), None);
    }

    #[test]
    fn a_malformed_journal_range_is_refused_with_its_text() {
        let refused = PrecisionTrailers::of_message("s\n\nPrecision-Journal-Range: nine\n");
        assert!(matches!(
            refused,
            Err(VersionControlError::MalformedJournalRange { ref text, .. }) if text == "nine"
        ));
    }

    #[test]
    fn an_evaluated_revision_survives_the_trailer_round_trip_in_full() {
        for revision in ["ab".repeat(20), "cd".repeat(32)] {
            let line = format!("Precision-Evaluated: {revision}");
            let trailers =
                PrecisionTrailers::of_message(&format!("checkpoint\n\n{line}\n")).unwrap();
            assert_eq!(trailers.render(), line);
        }
    }

    #[test]
    fn malformed_evaluation_revisions_are_refused_instead_of_silently_ignored() {
        for revision in [
            String::new(),
            "a".repeat(39),
            "A".repeat(40),
            "g".repeat(64),
        ] {
            let message = format!("checkpoint\n\nPrecision-Evaluated: {revision}\n");
            let error = PrecisionTrailers::of_message(&message).unwrap_err();
            let VersionControlError::MalformedEvaluatedRevision { text, source } = &error else {
                panic!("typed evaluation revision refusal: {error:?}");
            };
            assert_eq!(text, &revision);
            let chained = std::error::Error::source(&error)
                .unwrap()
                .downcast_ref::<RevisionIdError>()
                .unwrap();
            assert!(std::ptr::eq(chained, source));
        }
    }

    #[test]
    fn evaluated_revision_is_written_at_every_tracking_level_only_when_requested() {
        for level in TrackingLevel::ALL {
            let original = request(level);
            assert_eq!(original.evaluated_revision(), None);
            assert_eq!(
                PrecisionTrailers::of_request(&original).evaluated_revision(),
                None
            );
            for text in ["ab".repeat(20), "cd".repeat(32)] {
                let revision = RevisionId::new(text.clone()).unwrap();
                let evaluated = CheckpointRequest::builder()
                    .attribution(original.attribution().clone())
                    .span(original.span())
                    .format(original.format())
                    .summary(original.summary())
                    .files(Vec::new())
                    .evaluated_revision(revision.clone())
                    .build();
                assert_eq!(evaluated.evaluated_revision(), Some(&revision));
                let message = PrecisionTrailers::message_of(&evaluated);
                assert!(message.ends_with(&format!(
                    "Precision-Format: 1.2.3\nPrecision-Evaluated: {text}\n"
                )));
                let read = PrecisionTrailers::of_message(&message).unwrap();
                assert_eq!(read.evaluated_revision(), Some(&revision));
                assert_eq!(read, PrecisionTrailers::of_request(&evaluated));
            }
        }
    }

    #[test]
    fn an_evaluation_line_in_the_message_body_cannot_certify_the_last_paragraph() {
        for separator in ["\n\n", "\r\n\r\n", "\r\n\n", "\n \t\r\n"] {
            for revision in ["a".repeat(40), String::new(), "invalid revision".to_owned()] {
                let message = format!(
                    "Precision-Evaluated: {revision}{separator}ordinary final paragraph\r\n"
                );
                assert_eq!(
                    PrecisionTrailers::of_message(&message)
                        .unwrap()
                        .evaluated_revision(),
                    None,
                    "separator {separator:?}, revision {revision:?}"
                );
            }
        }
    }

    #[test]
    fn windows_trailer_lines_keep_their_order_and_checked_evaluation() {
        let revision = "a".repeat(40);
        let message = format!(
            "summary\r\n\r\nPrecision-Client: first\r\nPrecision-Evaluated: {revision}\r\nPrecision-Client: last\r\n"
        );
        let trailers = PrecisionTrailers::of_message(&message).unwrap();
        assert_eq!(trailers.client(), Some("last"));
        assert_eq!(
            trailers.evaluated_revision(),
            Some(&RevisionId::new(revision.clone()).unwrap())
        );
        assert_eq!(
            trailers.render(),
            format!("Precision-Client: last\nPrecision-Evaluated: {revision}")
        );
    }
}
