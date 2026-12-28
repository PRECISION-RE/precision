use crate::ReadSelector;
use precision_binary_model::InputIdentity;
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Complete semantic outcome digest for one neutral query.
///
/// Ordered by selector, then witness: the order of a certificate's observations.
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    bon::Builder,
    Serialize,
    Deserialize,
    WireModel,
    WireSource,
)]
#[serde(deny_unknown_fields)]
#[wire(view = ReadObservationView)]
#[wire_source(error = ReadObservationSourceError, constructed, buffered_error = ReadObservationBufferedSourceError)]
pub struct ReadObservation {
    selector: ReadSelector,
    witness: InputIdentity,
}
impl ReadObservation {
    /// Query whose result was actually consulted.
    #[must_use]
    pub const fn selector(&self) -> &ReadSelector {
        &self.selector
    }
    /// Exact complete outcome identity.
    #[must_use]
    pub const fn witness(&self) -> InputIdentity {
        self.witness
    }
}
