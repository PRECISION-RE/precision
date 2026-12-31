use std::fmt;

use precision_attribution::{DecisionOrigin, TrackedAttribution};

/// What the journal says about who made an undo or a redo that the caller may not reverse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevertAuthor {
    /// The recorded origin is a human.
    Human,
    /// The entry is recorded as another's, or its tracking level kept no origin.
    NotRecordedAsCaller,
}

impl RevertAuthor {
    /// The author that `attribution` records for an entry the caller does not own.
    pub(crate) fn of(attribution: &TrackedAttribution) -> Self {
        let origin = match attribution {
            TrackedAttribution::Complete(record) => Some(record.decision_origin()),
            TrackedAttribution::Reduced(reduced) => Some(reduced.decision_origin()),
            TrackedAttribution::Minimal(_) => None,
        };
        match origin {
            Some(DecisionOrigin::Human) => Self::Human,
            Some(DecisionOrigin::Llm) | None => Self::NotRecordedAsCaller,
        }
    }
}

impl fmt::Display for RevertAuthor {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Human => "was made by a human",
            Self::NotRecordedAsCaller => "is not recorded as this caller's",
        })
    }
}
