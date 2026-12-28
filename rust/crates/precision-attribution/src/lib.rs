//! Attribution record of every change and the tracking levels that reduce it.

#![forbid(unsafe_code)]

mod field;
mod record;
mod tracking;

pub use field::{
    AttributionField, AuthorKind, AuthorName, ClientKind, ClientName, ModelKind, ModelName,
};
pub use record::{AttributionRecord, DecisionOrigin, LlmParticipation, LlmPresenceKind};
pub use tracking::{
    AttributionEntry, AttributionEntryView, MinimalAttribution, ReducedAttribution,
    TrackedAttribution, TrackingLevel,
};
