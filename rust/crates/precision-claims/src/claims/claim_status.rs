use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Whether the producer still stands behind a claim.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    WireModel,
    WireSource,
)]
#[serde(rename_all = "snake_case")]
#[wire(view = ClaimStatusView)]
#[wire_source(error = ClaimStatusSourceError, constructed, buffered_error = ClaimStatusBufferedSourceError)]
pub enum ClaimStatus {
    /// The claim takes part in arbitration.
    Active,
    /// The producer retracted the claim; it stays recorded and no longer takes part in arbitration.
    Retracted,
}
