use precision_attribution::{DecisionOrigin, TrackedAttribution};
use precision_contract::precision::annotation::v1 as wire;

/// Exact projection of identity fields retained at recording time.
pub(super) struct TrackedAttributionMapping;

impl TrackedAttributionMapping {
    pub(super) fn attribution(attribution: &TrackedAttribution) -> wire::TrackedAttribution {
        use wire::tracked_attribution::Level;

        let level = match attribution {
            TrackedAttribution::Complete(record) => Level::from(wire::CompleteAttribution {
                client: record.client().as_str().to_owned(),
                author: record.author().as_str().to_owned(),
                llm: record
                    .llm()
                    .map(|llm| wire::LlmParticipation {
                        model: llm.model().map(|model| model.as_str().to_owned()),
                        decision_origin: Self::origin(llm.decision_origin()).into(),
                        ..wire::LlmParticipation::default()
                    })
                    .into(),
                ..wire::CompleteAttribution::default()
            }),
            TrackedAttribution::Reduced(record) => Level::from(wire::ReducedAttribution {
                client: record.client().as_str().to_owned(),
                decision_origin: Self::origin(record.decision_origin()).into(),
                ..wire::ReducedAttribution::default()
            }),
            TrackedAttribution::Minimal(record) => Level::from(wire::MinimalAttribution {
                client: record.client().as_str().to_owned(),
                ..wire::MinimalAttribution::default()
            }),
        };
        wire::TrackedAttribution {
            level: Some(level),
            ..wire::TrackedAttribution::default()
        }
    }

    const fn origin(origin: DecisionOrigin) -> wire::DecisionOrigin {
        match origin {
            DecisionOrigin::Human => wire::DecisionOrigin::DECISION_ORIGIN_HUMAN,
            DecisionOrigin::Llm => wire::DecisionOrigin::DECISION_ORIGIN_LLM,
        }
    }
}
