use std::collections::BTreeMap;

use super::assessed_claim::{AssessedClaim, Assessment};
use super::claim_standing::ClaimStanding;
use super::claim_standings::ClaimStandings;
use super::comment_entry::CommentEntry;
use super::comment_group::CommentGroup;
use super::effective_value::EffectiveValue;
use super::fact_resolution::FactResolution;
use crate::policies::Rank;
use crate::provenance::{EvidenceClass, SourceClass};
use crate::value::FactValue;

/// Arbitrates the comment slot of one element: every comment is kept, grouped by source class.
///
/// Comments never conflict. `assessed` holds every claim about the slot.
pub(super) fn resolve_comments(assessed: &[AssessedClaim<'_>]) -> FactResolution {
    let mut standings = ClaimStandings::default();
    let mut groups: BTreeMap<SourceClass, (Rank, Vec<CommentEntry>)> = BTreeMap::new();
    for entry in assessed {
        let id = entry.claim.id();
        let Assessment::Live(rank) = entry.assessment else {
            if let Some(standing) = entry.assessment.standing_out_of_play() {
                standings.insert(id, standing);
            }
            continue;
        };
        let FactValue::Comment { text } = entry.claim.content().value() else {
            standings.insert(id, ClaimStanding::Unranked);
            continue;
        };
        standings.insert(id, ClaimStanding::Effective);
        let comment = CommentEntry::builder()
            .claim(id)
            .text(text.clone())
            .evidence(entry.claim.content().evidence())
            .build();
        let group = groups
            .entry(entry.claim.content().source())
            .or_insert_with(|| (rank, Vec::new()));
        group.0 = group.0.min(rank);
        group.1.push(comment);
    }

    let mut ordered: Vec<(Rank, SourceClass, Vec<CommentEntry>)> = groups
        .into_iter()
        .map(|(source, (rank, entries))| (rank, source, entries))
        .collect();
    ordered.sort_by_key(|(rank, source, _)| (*rank, *source));
    let groups = ordered
        .into_iter()
        .map(|(_, source, mut entries)| {
            entries
                .sort_by_key(|entry| -> (EvidenceClass, _) { (entry.evidence(), entry.claim()) });
            CommentGroup::builder()
                .source(source)
                .entries(entries)
                .build()
        })
        .collect();

    FactResolution {
        value: EffectiveValue::Comments { groups },
        standings,
        conflicts: Vec::new(),
    }
}
