use super::value_support::ValueSupport;
use crate::{facts::FactKey, value::FunctionBody};
use bon::Builder;
use serde::{Deserialize, Serialize};

/// Effective function coverage and claim support at one fact slot.
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    Hash,
    Builder,
    Serialize,
    Deserialize,
    precision_wire_model_derive::WireModel,
)]
#[serde(deny_unknown_fields)]
#[wire(view = BoundarySupportView)]
pub struct BoundarySupport {
    fact: FactKey,
    support: ValueSupport<FunctionBody>,
}

impl BoundarySupport {
    /// Function entry and boundary fact kind.
    #[must_use]
    pub const fn fact(&self) -> FactKey {
        self.fact
    }

    /// Effective coverage and every claim supporting it.
    #[must_use]
    pub const fn support(&self) -> &ValueSupport<FunctionBody> {
        &self.support
    }
}
