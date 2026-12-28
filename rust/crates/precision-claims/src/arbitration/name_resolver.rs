use std::collections::BTreeMap;

use super::assessed_claim::{AssessedClaim, Assessment};
use super::claim_precedence::ClaimPrecedence;
use super::claim_standing::ClaimStanding;
use super::claim_standings::ClaimStandings;
use super::effective_value::EffectiveValue;
use super::fact_resolution::FactResolution;
use super::name_support::NameSupport;
use super::primary_name::PrimaryName;
use super::value_conflict::conflict_among;
use super::value_contest::ValueContest;
use super::value_proposal::ValueProposal;
use crate::claims::ClaimId;
use crate::facts::FactKey;
use crate::value::{FactValue, NameRole, SymbolName};

/// The claims of a name slot sorted by what they do there.
struct SortedNameClaims<'a> {
    standings: ClaimStandings,
    proposals: Vec<ValueProposal<'a, SymbolName>>,
    aliases: BTreeMap<&'a SymbolName, Vec<ClaimId>>,
}

impl<'a> SortedNameClaims<'a> {
    /// Sorts the claims: the ones out of play get their standing, the live ones propose a primary name or an alias.
    fn sort(assessed: &[AssessedClaim<'a>]) -> Self {
        let mut sorted = Self {
            standings: ClaimStandings::default(),
            proposals: Vec::new(),
            aliases: BTreeMap::new(),
        };
        let suppressed = ClaimPrecedence::collect(assessed).suppressed(None);
        for entry in assessed {
            let id = entry.claim.id();
            let Assessment::Live(rank) = entry.assessment else {
                if let Some(standing) = entry.assessment.standing_out_of_play() {
                    sorted.standings.insert(id, standing);
                }
                continue;
            };
            if suppressed.contains(&id) {
                sorted.standings.insert(id, ClaimStanding::Overruled);
                continue;
            }
            match entry.claim.content().value() {
                FactValue::Name {
                    name,
                    role: NameRole::Primary,
                } => sorted.proposals.push(ValueProposal {
                    claim: id,
                    value: name,
                    rank,
                    evidence: entry.ranked_evidence,
                }),
                FactValue::Name {
                    name,
                    role: NameRole::Alias,
                } => {
                    sorted.aliases.entry(name).or_default().push(id);
                    sorted.standings.insert(id, ClaimStanding::Effective);
                }
                FactValue::DataType { .. }
                | FactValue::Prototype { .. }
                | FactValue::CallingConvention { .. }
                | FactValue::Comment { .. }
                | FactValue::NoReturn { .. }
                | FactValue::FunctionBoundaries { .. }
                | FactValue::CallTargets { .. }
                | FactValue::CrossReferences { .. }
                | FactValue::SwitchLayout { .. }
                | FactValue::SwitchTargets { .. } => {
                    sorted.standings.insert(id, ClaimStanding::Unranked);
                }
            }
        }
        sorted
    }
}

/// Arbitrates the name slot of one element: one primary name, the other true names kept as aliases.
///
/// `assessed` holds every claim about the slot, sorted by claim identifier.
pub(super) fn resolve_names(fact: FactKey, assessed: &[AssessedClaim<'_>]) -> FactResolution {
    let SortedNameClaims {
        mut standings,
        proposals,
        mut aliases,
    } = SortedNameClaims::sort(assessed);
    let contest = ValueContest::decide(&proposals, &mut standings);
    let conflict = conflict_among(fact, &proposals, &contest, None);

    let primary = match contest.winner() {
        Some((name, claims)) => PrimaryName::Resolved {
            name: NameSupport::builder()
                .name(name.clone())
                .claims(claims.to_vec())
                .build(),
        },
        None if contest.contenders.is_empty() => PrimaryName::Absent,
        None => PrimaryName::Unresolved {
            candidates: contest
                .contenders
                .iter()
                .map(|(name, claims)| {
                    NameSupport::builder()
                        .name((*name).clone())
                        .claims(claims.clone())
                        .build()
                })
                .collect(),
        },
    };
    if let PrimaryName::Resolved { name } = &primary {
        aliases.remove(name.name());
    }
    let aliases = aliases
        .into_iter()
        .map(|(name, claims)| {
            NameSupport::builder()
                .name(name.clone())
                .claims(claims)
                .build()
        })
        .collect();

    FactResolution {
        value: EffectiveValue::Name { primary, aliases },
        standings,
        conflicts: conflict.into_iter().collect(),
    }
}
