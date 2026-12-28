use crate::claims::ClaimId;
use crate::policies::Rank;
use crate::provenance::EvidenceClass;

/// Live assertion participating in a ranked value contest.
pub(super) struct ValueProposal<'a, T> {
    pub(super) claim: ClaimId,
    pub(super) value: &'a T,
    pub(super) rank: Rank,
    pub(super) evidence: EvidenceClass,
}

impl<T> ValueProposal<'_, T> {
    /// Policy rank followed by evidence; human decisions ignore evidence rank.
    pub(super) const fn key(&self) -> (Rank, EvidenceClass) {
        self.rank.contest_key(self.evidence)
    }
}
