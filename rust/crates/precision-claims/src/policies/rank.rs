use crate::provenance::EvidenceClass;

/// Place of a claim in the ranking of its fact slot; the lower rank wins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Rank {
    /// A human decision, which no ranking can place below another class.
    Pinned,
    /// Index of the first ranking entry covering the claim.
    Listed(usize),
}

impl Rank {
    /// Order of two assertions: their rank, then their evidence, which a human decision ignores.
    pub(crate) const fn contest_key(self, evidence: EvidenceClass) -> (Self, EvidenceClass) {
        match self {
            Self::Pinned => (Self::Pinned, EvidenceClass::Exact),
            Self::Listed(_) => (self, evidence),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Rank;

    #[test]
    fn a_pinned_rank_wins_over_every_listed_rank() {
        assert!(Rank::Pinned < Rank::Listed(0));
    }

    #[test]
    fn an_earlier_entry_wins_over_a_later_one() {
        assert!(Rank::Listed(0) < Rank::Listed(1));
    }
}
