use precision_binary_model::InputIdentity;
use precision_claims::SelectedAnalysisSet;
use precision_project_format::{EmissionError, EmissionMode, HashSink, emit_scoped};
use serde::{Deserialize, Serialize};

/// Identity of a complete selected-analysis set, the continuation binding of its listing.
///
/// It is the identity emission of the whole set: every sorted selection with its complete request and
/// every attribution field it was selected by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SelectionDigest(InputIdentity);

impl SelectionDigest {
    /// Digest of `selections`, borrowed without copying any selection.
    ///
    /// # Errors
    ///
    /// [`EmissionError`] when the selection cannot be emitted in its identity form.
    pub fn of(selections: &SelectedAnalysisSet) -> Result<Self, EmissionError> {
        let mut sink = HashSink::new();
        emit_scoped(selections, EmissionMode::Identity, &mut sink)?;
        Ok(Self(sink.finish()))
    }
}

#[cfg(test)]
mod tests {
    use precision_attribution::{
        AttributionRecord, AuthorName, ClientName, DecisionOrigin, LlmParticipation, ModelName,
        TrackingLevel,
    };
    use precision_binary_model::{InputIdentity, VirtualAddress};
    use precision_claims::{
        AnalysisRequest, NamespaceId, Producer, ProducerName, ProducerVersion, SelectedAnalysis,
        SelectedAnalysisSet,
    };

    use super::SelectionDigest;

    fn selection(namespace: u8, entry: u64, llm: bool) -> SelectedAnalysis {
        let record = AttributionRecord::builder()
            .client(ClientName::new("cli").unwrap())
            .author(AuthorName::new("auteur").unwrap())
            .build();
        let record = if llm {
            AttributionRecord::builder()
                .client(record.client().clone())
                .author(record.author().clone())
                .llm(LlmParticipation::new(
                    Some(ModelName::new("modele").unwrap()),
                    DecisionOrigin::Llm,
                ))
                .build()
        } else {
            record
        };
        SelectedAnalysis::builder()
            .namespace(NamespaceId::new(InputIdentity::from_digest(
                [namespace; 32],
            )))
            .request(
                AnalysisRequest::builder()
                    .input(InputIdentity::of_content(b"actual input"))
                    .producer(
                        Producer::builder()
                            .name(ProducerName::new("native").unwrap())
                            .version(ProducerVersion::new("fixture").unwrap())
                            .build(),
                    )
                    .additional_entries(vec![VirtualAddress::new(entry)])
                    .minimum_string_characters(u32::MAX)
                    .build(),
            )
            .selected_by(TrackingLevel::Complete.project(&record))
            .build()
    }

    fn digest(selections: Vec<SelectedAnalysis>) -> SelectionDigest {
        SelectionDigest::of(&SelectedAnalysisSet::new(selections).unwrap()).unwrap()
    }

    #[test]
    fn the_same_selection_has_the_same_digest_whatever_its_listing_order() {
        let first = selection(1, 0, false);
        let second = selection(2, 0, false);
        assert_eq!(
            digest(vec![first.clone(), second.clone()]),
            digest(vec![second, first])
        );
    }

    #[test]
    fn a_changed_request_changes_the_digest() {
        assert_ne!(
            digest(vec![selection(1, 0, false)]),
            digest(vec![selection(1, 1, false)])
        );
    }

    #[test]
    fn an_attribution_only_change_changes_the_digest() {
        assert_ne!(
            digest(vec![selection(1, 0, false)]),
            digest(vec![selection(1, 0, true)])
        );
    }
}
