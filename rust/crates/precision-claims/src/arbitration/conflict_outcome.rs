use serde::{Deserialize, Serialize};

use crate::claims::ClaimId;

/// How arbitration left the facts participating in a conflict.
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    Hash,
    Serialize,
    Deserialize,
    precision_wire_model_derive::WireModel,
)]
#[serde(tag = "outcome", rename_all = "snake_case", deny_unknown_fields)]
#[wire(view = ConflictOutcomeView)]
pub enum ConflictOutcome {
    /// The listed claims support the effective values, including cross-fact participants.
    Chosen {
        /// Claims asserting the effective values, sorted.
        claims: Vec<ClaimId>,
    },
    /// The evidence cannot separate the disputed values.
    Unresolved,
}
