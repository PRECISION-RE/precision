use serde::{Deserialize, Serialize};

use super::combiner::Combiner;
use super::rank::Rank;
use super::rank_entry::RankEntry;
use crate::provenance::{EvidenceClass, SourceClass};

/// Policy of one kind of fact: how its claims combine and which sources outrank which.
///
/// The human decision outranks every other class whatever the ranking says, so no ranking can let
/// an automatic source displace a human decision.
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
#[serde(deny_unknown_fields)]
#[wire(view = KindPolicyView)]
pub struct KindPolicy {
    combiner: Combiner,
    ranking: Vec<RankEntry>,
}

#[bon::bon]
impl KindPolicy {
    /// Policy combining claims with `combiner` and ranking them by `ranking`, best first.
    ///
    /// A claim that no entry covers has no rank and takes no part in the effective value.
    #[must_use]
    #[builder(finish_fn = build)]
    pub const fn new(combiner: Combiner, ranking: Vec<RankEntry>) -> Self {
        Self { combiner, ranking }
    }

    /// Admits this combiner for the target fact kind.
    ///
    /// # Errors
    /// [`crate::PolicyError::CombinerMismatch`] when the combiner cannot represent this kind.
    pub fn validate_for(&self, kind: crate::FactKind) -> Result<(), crate::PolicyError> {
        if self.combiner.suits(kind) {
            Ok(())
        } else {
            Err(crate::PolicyError::CombinerMismatch {
                kind,
                combiner: self.combiner,
            })
        }
    }

    /// How the claims combine.
    #[must_use]
    pub const fn combiner(&self) -> Combiner {
        self.combiner
    }

    /// The ranking, best first.
    #[must_use]
    pub fn ranking(&self) -> &[RankEntry] {
        &self.ranking
    }

    /// Rank of a claim of `source` with `evidence`, `None` when the policy gives it none.
    pub(crate) fn rank_of(&self, source: SourceClass, evidence: EvidenceClass) -> Option<Rank> {
        match self.rank_of_checked(source, evidence, &mut || {
            Ok::<_, std::convert::Infallible>(())
        }) {
            Ok(rank) => rank,
            Err(never) => match never {},
        }
    }

    /// Finds the original rank while checking each ranking entry.
    pub(crate) fn rank_of_checked<E>(
        &self,
        source: SourceClass,
        evidence: EvidenceClass,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Option<Rank>, E> {
        checkpoint()?;
        if source == SourceClass::HumanDecision {
            return Ok(Some(Rank::Pinned));
        }
        for (index, entry) in self.ranking.iter().enumerate() {
            checkpoint()?;
            if entry.covers(source, evidence) {
                return Ok(Some(Rank::Listed(index)));
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::{Combiner, KindPolicy, Rank, RankEntry};
    use crate::provenance::{EvidenceClass, SourceClass};

    fn policy() -> KindPolicy {
        KindPolicy::builder()
            .combiner(Combiner::PrimaryWithAliases)
            .ranking(vec![
                RankEntry::only()
                    .source(SourceClass::DebugInformation)
                    .evidence(EvidenceClass::Exact)
                    .build(),
                RankEntry::any(SourceClass::AnalysisHeuristic),
            ])
            .build()
    }

    #[test]
    fn checked_ranking_preserves_rank_and_stops_before_later_entries() {
        let policy = policy();
        let mut checks = 0;
        let rank = policy
            .rank_of_checked(
                SourceClass::AnalysisHeuristic,
                EvidenceClass::Exact,
                &mut || {
                    checks += 1;
                    Ok::<_, ()>(())
                },
            )
            .unwrap();
        assert_eq!(
            rank,
            policy.rank_of(SourceClass::AnalysisHeuristic, EvidenceClass::Exact)
        );
        assert_eq!(checks, 3);
        let mut checks = 0;
        let stopped = policy.rank_of_checked(
            SourceClass::AnalysisHeuristic,
            EvidenceClass::Exact,
            &mut || {
                checks += 1;
                Err("stop")
            },
        );
        assert!(matches!(stopped, Err("stop")));
        assert_eq!(checks, 1);
    }

    #[test]
    fn the_first_covering_entry_gives_the_rank() {
        assert_eq!(
            policy().rank_of(SourceClass::DebugInformation, EvidenceClass::Exact),
            Some(Rank::Listed(0))
        );
        assert_eq!(
            policy().rank_of(SourceClass::AnalysisHeuristic, EvidenceClass::Unanchored),
            Some(Rank::Listed(1))
        );
    }

    #[test]
    fn a_claim_no_entry_covers_has_no_rank() {
        assert_eq!(
            policy().rank_of(SourceClass::DebugInformation, EvidenceClass::Reanchored),
            None
        );
        assert_eq!(
            policy().rank_of(SourceClass::LlmSuggestion, EvidenceClass::Exact),
            None
        );
    }

    #[test]
    fn a_human_decision_is_pinned_even_when_the_ranking_omits_it() {
        assert_eq!(
            policy().rank_of(SourceClass::HumanDecision, EvidenceClass::Unanchored),
            Some(Rank::Pinned)
        );
    }
}
