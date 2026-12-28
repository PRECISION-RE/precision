use super::assessed_claim::{AssessedClaim, Assessment};
use super::claim_precedence::ClaimPrecedence;
use super::claim_standing::ClaimStanding;
use super::claim_standings::ClaimStandings;
use super::value_proposal::ValueProposal;
use crate::claims::Claim;

/// Ranked values and retained standings after kind-specific eligibility checks.
pub(super) struct ValueClaims<'a, T> {
    pub(super) standings: ClaimStandings,
    pub(super) proposals: Vec<ValueProposal<'a, T>>,
    pub(super) precedence: ClaimPrecedence<'a>,
}

impl<'a, T> ValueClaims<'a, T> {
    /// Selects values only from applicable, active and ranked claims.
    pub(super) fn collect(
        assessed: &[AssessedClaim<'a>],
        mut select: impl FnMut(&'a Claim) -> Option<&'a T>,
    ) -> Self {
        let mut standings = ClaimStandings::default();
        let mut proposals = Vec::new();
        let precedence = ClaimPrecedence::collect(assessed);
        let suppressed = precedence.suppressed(None);
        for entry in assessed {
            let claim = entry.claim;
            if let Some(standing) = entry.assessment.standing_out_of_play() {
                standings.insert(claim.id(), standing);
                continue;
            }
            let Assessment::Live(rank) = entry.assessment else {
                continue;
            };
            if suppressed.contains(&claim.id()) {
                standings.insert(claim.id(), ClaimStanding::Overruled);
                continue;
            }
            if let Some(value) = select(claim) {
                proposals.push(ValueProposal {
                    claim: claim.id(),
                    value,
                    rank,
                    evidence: entry.ranked_evidence,
                });
            } else {
                standings.insert(claim.id(), ClaimStanding::Unranked);
            }
        }
        Self {
            standings,
            proposals,
            precedence,
        }
    }
}
