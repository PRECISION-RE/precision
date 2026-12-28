use serde::Serialize;
use std::collections::BTreeSet;

use super::conflict::Conflict;
use super::resolved_fact::ResolvedFact;
use crate::facts::FactKey;

/// Result of arbitration over a set of claims: the effective value of every fact slot and the conflicts found.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
pub struct Resolution {
    facts: Vec<ResolvedFact>,
    conflicts: Vec<Conflict>,
}

#[bon::bon]
impl Resolution {
    /// Sorted slots whose effective outcome or support differs from `previous`.
    ///
    /// Claim standings and conflict attention do not participate in this comparison.
    #[must_use]
    pub fn changed_values(&self, previous: &Self) -> Vec<FactKey> {
        let slots: BTreeSet<_> = self
            .facts
            .iter()
            .chain(&previous.facts)
            .map(ResolvedFact::fact)
            .collect();
        slots
            .into_iter()
            .filter(|fact| {
                self.fact(fact).map(ResolvedFact::value)
                    != previous.fact(fact).map(ResolvedFact::value)
            })
            .collect()
    }

    /// Resolution made of `facts`, sorted by slot, and `conflicts`, sorted by identifier.
    #[must_use]
    #[builder]
    pub(super) fn new(facts: Vec<ResolvedFact>, conflicts: Vec<Conflict>) -> Self {
        Self { facts, conflicts }
    }

    /// Every fact slot some claim was made about, sorted by slot.
    #[must_use]
    pub fn facts(&self) -> &[ResolvedFact] {
        &self.facts
    }

    /// The resolved slot of `fact`, `None` when no claim was made about it.
    #[must_use]
    pub fn fact(&self, fact: &FactKey) -> Option<&ResolvedFact> {
        self.facts
            .binary_search_by(|resolved| resolved.fact().cmp(fact))
            .ok()
            .and_then(|index| self.facts.get(index))
    }

    /// Every conflict found, sorted by identifier.
    #[must_use]
    pub fn conflicts(&self) -> &[Conflict] {
        &self.conflicts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ClaimStandings;
    use crate::{ClaimId, ClaimStanding, EffectiveValue, Element, FactKind};
    use precision_binary_model::{InputIdentity, StageAddress, VirtualAddress};

    #[test]
    fn empty_resolutions_have_no_changed_read_slots() {
        let empty = Resolution::builder()
            .facts(Vec::new())
            .conflicts(Vec::new())
            .build();
        assert_eq!(empty.changed_values(&empty), []);
    }

    #[test]
    fn changed_standings_do_not_change_the_effective_read_outcome() {
        let fact = FactKey::builder()
            .element(Element::new(
                InputIdentity::of_content(b"image"),
                StageAddress::RuntimeImage(VirtualAddress::new(1)),
            ))
            .kind(FactKind::Comment)
            .build();
        let resolved = |standing| {
            Resolution::builder()
                .facts(vec![
                    ResolvedFact::builder()
                        .fact(fact)
                        .value(EffectiveValue::Comments { groups: Vec::new() })
                        .standings(ClaimStandings::from([(
                            ClaimId::from_digest([1; 32]),
                            standing,
                        )]))
                        .build(),
                ])
                .conflicts(Vec::new())
                .build()
        };
        let before = resolved(ClaimStanding::Overruled);
        let after = resolved(ClaimStanding::Retracted);
        assert_eq!(after.changed_values(&before), []);
        let empty = Resolution::builder()
            .facts(Vec::new())
            .conflicts(Vec::new())
            .build();
        assert_eq!(after.changed_values(&empty), [fact]);
        assert_eq!(empty.changed_values(&after), [fact]);
    }
}
