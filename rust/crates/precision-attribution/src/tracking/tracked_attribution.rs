use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

use super::attribution_entry::AttributionEntry;
use super::attribution_entry_view::AttributionEntryView;
use super::minimal_attribution::MinimalAttribution;
use super::reduced_attribution::ReducedAttribution;
use super::tracking_level::TrackingLevel;
use crate::field::{AttributionField, ClientName, ModelName};
use crate::record::AttributionRecord;

/// Attribution as kept by one tracking level; fields the level drops cannot be represented.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, WireModel, WireSource)]
#[serde(tag = "level", rename_all = "snake_case")]
#[wire(view = TrackedAttributionView)]
#[wire_source(error = TrackedAttributionSourceError, constructed, borrowed, buffered_error = TrackedAttributionBufferedSourceError)]
pub enum TrackedAttribution {
    /// Every field of the record.
    Complete(AttributionRecord),
    /// The client and who made the decision, a human or the LLM.
    Reduced(ReducedAttribution),
    /// The client only.
    Minimal(MinimalAttribution),
}

impl TrackedAttribution {
    /// Level that produced this attribution.
    #[must_use]
    pub const fn level(&self) -> TrackingLevel {
        match self {
            Self::Complete(_) => TrackingLevel::Complete,
            Self::Reduced(_) => TrackingLevel::Reduced,
            Self::Minimal(_) => TrackingLevel::Minimal,
        }
    }

    /// Surface that made the change; every level keeps it.
    #[must_use]
    pub const fn client(&self) -> &ClientName {
        match self {
            Self::Complete(record) => record.client(),
            Self::Reduced(reduced) => reduced.client(),
            Self::Minimal(minimal) => minimal.client(),
        }
    }

    /// Fields kept with their values as text, in the order of [`TrackingLevel::retained_fields`].
    ///
    /// A complete record without a declared model has no model entry.
    #[must_use]
    pub fn entries(&self) -> Vec<AttributionEntry> {
        self.entry_views()
            .map(|entry| AttributionEntry::new(entry.field(), entry.value()))
            .collect()
    }

    /// Borrowed fields in [`TrackingLevel::retained_fields`] order, omitting an undeclared model.
    pub fn entry_views(&self) -> impl Iterator<Item = AttributionEntryView<'_>> {
        self.level().retained_fields().iter().filter_map(|&field| {
            self.entry_value(field).map(|value| {
                AttributionEntryView::builder()
                    .field(field)
                    .value(value)
                    .build()
            })
        })
    }

    fn entry_value(&self, field: AttributionField) -> Option<&str> {
        match field {
            AttributionField::Client => Some(self.client().as_str()),
            AttributionField::Author => match self {
                Self::Complete(record) => Some(record.author().as_str()),
                Self::Reduced(_) | Self::Minimal(_) => None,
            },
            AttributionField::LlmPresence => match self {
                Self::Complete(record) => Some(record.llm_presence().name()),
                Self::Reduced(_) | Self::Minimal(_) => None,
            },
            AttributionField::Model => match self {
                Self::Complete(record) => record.model().map(ModelName::as_str),
                Self::Reduced(_) | Self::Minimal(_) => None,
            },
            AttributionField::DecisionOrigin => match self {
                Self::Complete(record) => Some(record.decision_origin().name()),
                Self::Reduced(reduced) => Some(reduced.decision_origin().name()),
                Self::Minimal(_) => None,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ops::ControlFlow;

    use precision_wire_model::{Projection, WireNode, WireText, project};

    use super::{AttributionEntry, AttributionField, TrackedAttribution, TrackingLevel};
    use crate::field::{AuthorName, ClientName, ModelName};
    use crate::record::{AttributionRecord, DecisionOrigin, LlmParticipation};

    fn assert_tagged_visits_stop_before_later_members(
        object: &dyn precision_wire_model::WireObject,
    ) {
        let mut visits = 0;
        assert_eq!(
            object.visit_members(&mut |_, _| {
                visits += 1;
                ControlFlow::Break(())
            }),
            ControlFlow::Break(())
        );
        assert_eq!(visits, 1);
        let mut forwarded_visits = 0;
        assert_eq!(
            object.visit_members(&mut |_, _| {
                forwarded_visits += 1;
                if forwarded_visits == 2 {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            }),
            ControlFlow::Break(())
        );
        assert_eq!(forwarded_visits, 2);
    }

    #[test]
    fn declared_attribution_views_preserve_complete_serde_shapes_and_original_text() {
        let participation = [
            None,
            Some(LlmParticipation::new(None, DecisionOrigin::Human)),
            Some(LlmParticipation::new(None, DecisionOrigin::Llm)),
            Some(LlmParticipation::new(
                Some(ModelName::new("modèle-𐐀").unwrap()),
                DecisionOrigin::Human,
            )),
            Some(LlmParticipation::new(
                Some(ModelName::new("modèle-𐐀").unwrap()),
                DecisionOrigin::Llm,
            )),
        ];
        for llm in participation {
            let complete = record("auteur-\"é\\𐐀", llm);
            for level in TrackingLevel::ALL {
                let retained = level.project(&complete);
                let expected = serde_json::to_value(&retained).unwrap();
                let view = retained.wire_view();
                let projected = project(&view, &mut |node| {
                    let WireNode::Object(object) = node else {
                        panic!("tagged attribution is an object")
                    };
                    let mut members = 0;
                    let mut author_checks = 0;
                    assert_eq!(
                        object.visit_members(&mut |name, node| {
                            let WireText::Utf8(name) = name else {
                                panic!("declared member name")
                            };
                            members += 1;
                            match node {
                                WireNode::Text(WireText::Utf8(text)) => {
                                    assert_eq!(Some(text), expected[name].as_str());
                                    if name == "client" {
                                        assert_eq!(
                                            text.as_ptr(),
                                            retained.client().as_str().as_ptr()
                                        );
                                    }
                                    if name == "author" {
                                        let TrackedAttribution::Complete(record) = &retained else {
                                            panic!("complete author attribution")
                                        };
                                        assert_eq!(
                                            text.as_ptr(),
                                            record.author().as_str().as_ptr()
                                        );
                                        author_checks += 1;
                                    }
                                }
                                WireNode::Object(llm) => {
                                    assert_eq!(name, "llm");
                                    let mut llm_members = 0;
                                    assert_eq!(
                                        llm.visit_members(&mut |field, value| {
                                            let WireText::Utf8(field) = field else {
                                                panic!("LLM field name")
                                            };
                                            let WireNode::Text(WireText::Utf8(text)) = value else {
                                                panic!("LLM field text")
                                            };
                                            llm_members += 1;
                                            assert_eq!(Some(text), expected[name][field].as_str());
                                            if field == "model" {
                                                let TrackedAttribution::Complete(record) =
                                                    &retained
                                                else {
                                                    panic!("complete LLM attribution")
                                                };
                                                assert_eq!(
                                                    text.as_ptr(),
                                                    record.model().unwrap().as_str().as_ptr()
                                                );
                                            }
                                            ControlFlow::Continue(())
                                        }),
                                        ControlFlow::Continue(())
                                    );
                                    assert_eq!(
                                        llm_members,
                                        expected[name].as_object().unwrap().len()
                                    );
                                }
                                _ => panic!("unexpected attribution field shape"),
                            }
                            ControlFlow::Continue(())
                        }),
                        ControlFlow::Continue(())
                    );
                    assert_eq!(members, expected.as_object().unwrap().len());
                    assert_eq!(author_checks, usize::from(level == TrackingLevel::Complete));
                    assert_tagged_visits_stop_before_later_members(object);
                    ControlFlow::Continue(())
                });
                assert!(matches!(projected, Ok(Projection::Completed)));
            }
        }
    }

    fn record(author: &str, llm: Option<LlmParticipation>) -> AttributionRecord {
        let builder = AttributionRecord::builder()
            .client(ClientName::new("mcp").unwrap())
            .author(AuthorName::new(author).unwrap());
        match llm {
            Some(participation) => builder.llm(participation).build(),
            None => builder.build(),
        }
    }

    fn llm_decided_with_model() -> LlmParticipation {
        LlmParticipation::new(
            Some(ModelName::new("model-test").unwrap()),
            DecisionOrigin::Llm,
        )
    }

    fn fields_of(attribution: &TrackedAttribution) -> Vec<AttributionField> {
        attribution
            .entries()
            .iter()
            .map(AttributionEntry::field)
            .collect()
    }

    #[test]
    fn complete_keeps_client_author_llm_presence_model_and_decision_origin() {
        let tracked =
            TrackingLevel::Complete.project(&record("gglinnk", Some(llm_decided_with_model())));
        assert_eq!(
            tracked.entries(),
            vec![
                AttributionEntry::new(AttributionField::Client, "mcp"),
                AttributionEntry::new(AttributionField::Author, "gglinnk"),
                AttributionEntry::new(AttributionField::LlmPresence, "present"),
                AttributionEntry::new(AttributionField::Model, "model-test"),
                AttributionEntry::new(AttributionField::DecisionOrigin, "llm"),
            ]
        );
    }

    #[test]
    fn borrowed_entries_keep_original_strings_at_every_tracking_level() {
        for participation in [
            None,
            Some(llm_decided_with_model()),
            Some(LlmParticipation::new(None, DecisionOrigin::Human)),
        ] {
            let full = record("author", participation);
            for level in TrackingLevel::ALL {
                let tracked = level.project(&full);
                for entry in tracked.entry_views() {
                    let expected = match entry.field() {
                        AttributionField::Client => tracked.client().as_str(),
                        AttributionField::Author => match &tracked {
                            TrackedAttribution::Complete(record) => record.author().as_str(),
                            _ => panic!("only complete retains an author"),
                        },
                        AttributionField::Model => match &tracked {
                            TrackedAttribution::Complete(record) => {
                                record.model().unwrap().as_str()
                            }
                            _ => panic!("only complete retains a model"),
                        },
                        AttributionField::LlmPresence => full.llm_presence().name(),
                        AttributionField::DecisionOrigin => full.decision_origin().name(),
                    };
                    assert_eq!(entry.value(), expected);
                    assert!(std::ptr::eq(entry.value().as_ptr(), expected.as_ptr()));
                }
                assert_eq!(
                    tracked
                        .entry_views()
                        .map(|entry| (entry.field(), entry.value()))
                        .collect::<Vec<_>>(),
                    tracked
                        .entries()
                        .iter()
                        .map(|entry| (entry.field(), entry.value()))
                        .collect::<Vec<_>>()
                );
            }
        }
    }

    #[test]
    fn reduced_keeps_the_client_and_the_decision_origin() {
        let tracked =
            TrackingLevel::Reduced.project(&record("gglinnk", Some(llm_decided_with_model())));
        assert_eq!(
            tracked.entries(),
            vec![
                AttributionEntry::new(AttributionField::Client, "mcp"),
                AttributionEntry::new(AttributionField::DecisionOrigin, "llm"),
            ]
        );
    }

    #[test]
    fn reduced_classifies_a_human_decision_in_an_llm_assisted_session_as_human() {
        let assisted_human = record(
            "gglinnk",
            Some(LlmParticipation::new(
                Some(ModelName::new("model-test").unwrap()),
                DecisionOrigin::Human,
            )),
        );
        let tracked = TrackingLevel::Reduced.project(&assisted_human);
        assert_eq!(tracked.entries().last().unwrap().value(), "human");
    }

    #[test]
    fn minimal_keeps_the_client_only() {
        let tracked =
            TrackingLevel::Minimal.project(&record("gglinnk", Some(llm_decided_with_model())));
        assert_eq!(
            tracked.entries(),
            vec![AttributionEntry::new(AttributionField::Client, "mcp")]
        );
    }

    #[test]
    fn every_level_keeps_exactly_its_retained_fields_for_a_fully_declared_record() {
        let full = record("gglinnk", Some(llm_decided_with_model()));
        for level in TrackingLevel::ALL {
            assert_eq!(
                fields_of(&level.project(&full)),
                level.retained_fields(),
                "{level}"
            );
        }
    }

    #[test]
    fn a_record_without_an_llm_keeps_every_retained_field_but_the_model() {
        let human = record("gglinnk", None);
        let complete = TrackingLevel::Complete.project(&human);
        assert_eq!(
            fields_of(&complete),
            vec![
                AttributionField::Client,
                AttributionField::Author,
                AttributionField::LlmPresence,
                AttributionField::DecisionOrigin,
            ]
        );
        assert_eq!(complete.entries().last().unwrap().value(), "human");
    }

    #[test]
    fn reduced_drops_the_author_the_llm_presence_and_the_model() {
        let by_one = record("gglinnk", Some(llm_decided_with_model()));
        let by_another = record(
            "someone-else",
            Some(LlmParticipation::new(None, DecisionOrigin::Llm)),
        );
        assert_eq!(
            TrackingLevel::Reduced.project(&by_one),
            TrackingLevel::Reduced.project(&by_another)
        );
        assert_ne!(
            TrackingLevel::Complete.project(&by_one),
            TrackingLevel::Complete.project(&by_another)
        );
    }

    #[test]
    fn reduced_tells_a_human_decision_from_an_llm_decision() {
        let by_llm = record("gglinnk", Some(llm_decided_with_model()));
        let by_human = record("gglinnk", None);
        assert_ne!(
            TrackingLevel::Reduced.project(&by_llm),
            TrackingLevel::Reduced.project(&by_human)
        );
    }

    #[test]
    fn minimal_drops_the_decision_origin() {
        let with_llm = record("gglinnk", Some(llm_decided_with_model()));
        let without_llm = record("gglinnk", None);
        assert_eq!(
            TrackingLevel::Minimal.project(&with_llm),
            TrackingLevel::Minimal.project(&without_llm)
        );
    }

    #[test]
    fn a_projection_reports_the_level_that_produced_it() {
        let full = record("gglinnk", None);
        for level in TrackingLevel::ALL {
            assert_eq!(level.project(&full).level(), level);
        }
    }

    #[test]
    fn every_level_keeps_the_client() {
        let full = record("gglinnk", None);
        for level in TrackingLevel::ALL {
            assert_eq!(level.project(&full).client().as_str(), "mcp");
        }
    }

    #[test]
    fn each_level_round_trips_through_its_tagged_json() {
        let full = record("gglinnk", Some(llm_decided_with_model()));
        for level in TrackingLevel::ALL {
            let tracked = level.project(&full);
            let json = serde_json::to_string(&tracked).unwrap();
            assert!(
                json.starts_with(&format!(r#"{{"level":"{level}""#)),
                "{json}"
            );
            assert_eq!(
                serde_json::from_str::<TrackedAttribution>(&json).unwrap(),
                tracked
            );
        }
    }

    #[test]
    fn a_reduced_payload_carrying_the_author_is_refused() {
        let json =
            r#"{"level":"reduced","client":"mcp","decision_origin":"llm","author":"gglinnk"}"#;
        assert!(serde_json::from_str::<TrackedAttribution>(json).is_err());
    }

    #[test]
    fn a_minimal_payload_carrying_a_decision_origin_is_refused() {
        let json = r#"{"level":"minimal","client":"mcp","decision_origin":"llm"}"#;
        assert!(serde_json::from_str::<TrackedAttribution>(json).is_err());
    }
}
