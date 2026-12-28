use super::claim_standings::ClaimStandings;
use super::conflict::Conflict;
use super::effective_value::EffectiveValue;

/// Outcome of arbitrating one fact slot, before it is assembled into the resolution.
pub(super) struct FactResolution {
    pub(super) value: EffectiveValue,
    pub(super) standings: ClaimStandings,
    pub(super) conflicts: Vec<Conflict>,
}
