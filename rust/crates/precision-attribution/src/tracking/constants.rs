//! Fields each tracking level keeps.

use crate::field::AttributionField;

/// Fields kept by the complete level, in the order they are recorded.
pub(super) const COMPLETE_FIELDS: [AttributionField; 5] = [
    AttributionField::Client,
    AttributionField::Author,
    AttributionField::LlmPresence,
    AttributionField::Model,
    AttributionField::DecisionOrigin,
];

/// Fields kept by the reduced level, in the order they are recorded.
pub(super) const REDUCED_FIELDS: [AttributionField; 2] =
    [AttributionField::Client, AttributionField::DecisionOrigin];

/// Fields kept by the minimal level.
pub(super) const MINIMAL_FIELDS: [AttributionField; 1] = [AttributionField::Client];
