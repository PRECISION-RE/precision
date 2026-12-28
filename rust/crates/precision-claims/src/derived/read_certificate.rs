use crate::ReadObservation;
use precision_wire_model::WireValue;
use serde::{Deserialize, Serialize};

/// Complete execution reads, retained even for a successful empty output.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "Vec<ReadObservation>")]
pub struct ReadCertificate(Vec<ReadObservation>);

impl WireValue for ReadCertificate {
    fn visit_root(
        &self,
        visitor: &mut ::precision_wire_model::NodeVisitor<'_>,
    ) -> ::std::ops::ControlFlow<()> {
        ::precision_wire_model::WireValue::visit_root(&self.0, visitor)
    }
}

impl ReadCertificate {
    /// Complete observations ordered by selector and witness, retaining conflicts.
    #[must_use]
    pub fn new(observations: Vec<ReadObservation>) -> Self {
        Self::new_with_checkpoint(observations, || Ok::<(), std::convert::Infallible>(()))
            .unwrap_or_else(|never| match never {})
    }

    /// Orders and deduplicates admitted observations under the original checkpoint.
    ///
    /// # Errors
    /// The first checkpoint refusal.
    pub fn new_with_checkpoint<E>(
        observations: Vec<ReadObservation>,
        mut checkpoint: impl FnMut() -> Result<(), E>,
    ) -> Result<Self, E> {
        super::read_certificate_order::order(observations, &mut checkpoint).map(Self)
    }
    /// Certificate of observations already in strictly increasing order: the canonical source's constructor.
    pub(crate) const fn from_canonical(observations: Vec<ReadObservation>) -> Self {
        Self(observations)
    }

    /// Every actual observation, without an implicit dependency ceiling.
    #[must_use]
    pub fn observations(&self) -> &[ReadObservation] {
        &self.0
    }
}

impl From<Vec<ReadObservation>> for ReadCertificate {
    fn from(observations: Vec<ReadObservation>) -> Self {
        Self::new(observations)
    }
}
