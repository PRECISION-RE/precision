use bon::Builder;
use serde::Serialize;

use super::claim_standings::ClaimStandings;
use super::effective_value::EffectiveValue;
use crate::facts::FactKey;

/// One fact slot after arbitration: its effective value and the standing of every claim made about it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Builder, Serialize)]
pub struct ResolvedFact {
    fact: FactKey,
    value: EffectiveValue,
    standings: ClaimStandings,
}

impl ResolvedFact {
    /// Fact slot.
    #[must_use]
    pub const fn fact(&self) -> FactKey {
        self.fact
    }

    /// Effective value.
    #[must_use]
    pub const fn value(&self) -> &EffectiveValue {
        &self.value
    }

    /// Standing of every claim made about the slot, the retracted and inapplicable ones included.
    #[must_use]
    pub const fn standings(&self) -> &ClaimStandings {
        &self.standings
    }
}
