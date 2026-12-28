use std::collections::{BTreeMap, BTreeSet};

use precision_binary_model::{FileOffset, ImageStage, InputIdentity, StageAddress, VirtualAddress};
use precision_claims::{
    Claim, ClaimContent, ClaimId, CrossReferenceKind, EffectiveValue, Element, FactKey, FactKind,
    FactValue, FunctionBody, Membership, NativeReference, Policy, Resolution, ScalarValue,
    SetExtent, SetValue, refutes_closed_set,
};
use precision_loader::LoadedImage;
use precision_pass_host::{PassBudget, PassStop};

use super::{ClaimedCoverage, Closure, ReferenceStatements, ReportStanding};
use crate::query::interval_index::{Interval, IntervalIndex};
use crate::query::{AddressPlacement, RowSupport};

#[cfg(test)]
mod tests;

/// What the effective facts of one input state about references and function coverage.
#[derive(Debug, Default)]
pub(in crate::query) struct ClaimOverlay {
    pub(in crate::query) references: BTreeMap<(StageAddress, StageAddress), ReferenceStatements>,
    closures: BTreeMap<(StageAddress, CrossReferenceKind), Vec<Closure>>,
    pub(in crate::query) coverage: BTreeMap<VirtualAddress, ClaimedCoverage>,
    /// The ranges of every claimed body.
    claimed: IntervalIndex,
    /// The ends of `references`, destination first.
    by_destination: BTreeSet<(StageAddress, StageAddress)>,
    /// Pairs of an excluding and a stating claim where the first decides against the second.
    pub(in crate::query) outranking: BTreeSet<(ClaimId, ClaimId)>,
    /// How each excluding claim stands against the direct transfers the report decoded at its source.
    pub(in crate::query) against_report: BTreeMap<ClaimId, ReportStanding>,
}

/// The claims of one view and how they rank against each other in one image.
#[derive(Clone, Copy)]
struct Ranking<'a> {
    policy: &'a Policy,
    input: InputIdentity,
    image: &'a LoadedImage,
}

impl Ranking<'_> {
    /// Whether the claim `excluder` decides against the claim `statement`.
    ///
    /// It does when it outranks it and the statement does not refute it as a closed set.
    fn decides(self, excluder: &ClaimContent, statement: &ClaimContent) -> bool {
        let witnesses = matches!(
            statement.value(),
            FactValue::CallTargets { targets } | FactValue::SwitchTargets { targets }
                if targets.extent() == SetExtent::Open
        );
        !(witnesses && refutes_closed_set(statement.source(), excluder.source()))
            && self.policy.outranks(excluder, statement)
    }

    /// How `excluder` stands against a direct transfer of `source` that the report decoded.
    fn against_report(self, excluder: &ClaimContent, source: StageAddress) -> ReportStanding {
        // The analysis states a call as an open call set too, which refutes a closed one.
        if excluder.fact().kind() == FactKind::CallTargets
            && refutes_closed_set(NativeReference::SOURCE, excluder.source())
        {
            let in_its_slot = excluder
                .element()
                .as_address()
                .is_some_and(|element| element.address().stage() == ImageStage::FileImage);
            return if in_its_slot {
                ReportStanding::Refuted
            } else {
                ReportStanding::Contests
            };
        }
        let slot = FactKey::builder()
            .element(Element::new(
                self.input,
                AddressPlacement::file_stage(self.image, source),
            ))
            .kind(FactKind::CrossReferences)
            .build();
        if self.policy.outranks_statement(
            excluder,
            &slot,
            NativeReference::SOURCE,
            NativeReference::EVIDENCE,
        ) {
            ReportStanding::Excludes
        } else {
            ReportStanding::Contests
        }
    }
}

impl ClaimOverlay {
    /// Every statement of `resolution` about `input`, under the budget of the query.
    ///
    /// `claims` are the claims `resolution` was made of, read only when one excludes what another states.
    pub(in crate::query) fn new(
        resolution: &Resolution,
        policy: &Policy,
        claims: &[Claim],
        input: InputIdentity,
        image: &LoadedImage,
        budget: &PassBudget<'_>,
    ) -> Result<Self, PassStop> {
        let mut overlay = Self::default();
        for fact in resolution.facts() {
            budget.checkpoint()?;
            let Some(element) = fact.fact().element().as_address() else {
                continue;
            };
            if element.input() != input {
                continue;
            }
            let source = AddressPlacement::runtime_stage(image, element.address());
            match fact.value() {
                EffectiveValue::CallTargets { targets } => {
                    overlay.add_set(image, source, CrossReferenceKind::Call, targets, false);
                }
                EffectiveValue::SwitchTargets { targets } => {
                    overlay.add_set(image, source, CrossReferenceKind::Jump, targets, true);
                }
                EffectiveValue::CrossReferences { references } => {
                    for member in references.entries() {
                        let destination =
                            AddressPlacement::runtime_stage(image, member.member().target());
                        overlay.add(
                            (source, destination),
                            member.member().kind(),
                            member.membership(),
                        );
                    }
                }
                EffectiveValue::FunctionBoundaries { body } => {
                    if let StageAddress::RuntimeImage(entry) = source {
                        overlay.add_coverage(image, entry, body);
                    }
                }
                _ => {}
            }
        }
        overlay.index();
        let ranking = Ranking {
            policy,
            input,
            image,
        };
        overlay.rank_exclusions(ranking, claims, budget)?;
        Ok(overlay)
    }

    /// Records which exclusions decide against which statements, the claimed ones and those of the report.
    fn rank_exclusions(
        &mut self,
        ranking: Ranking<'_>,
        claims: &[Claim],
        budget: &PassBudget<'_>,
    ) -> Result<(), PassStop> {
        let mut excluders: BTreeSet<(StageAddress, ClaimId)> = self
            .closures
            .iter()
            .flat_map(|(&(source, _), closures)| {
                closures.iter().flat_map(move |closure| {
                    closure.claims.iter().map(move |&claim| (source, claim))
                })
            })
            .collect();
        let mut pairs = BTreeSet::new();
        for (&(source, destination), found) in &self.references {
            for (&relation, stated) in &found.relations {
                budget.checkpoint()?;
                excluders.extend(stated.excluding.iter().map(|&claim| (source, claim)));
                let closing = self.closed_out(source, relation, Some(destination));
                for excluding in stated.excluding.iter().copied().chain(closing) {
                    pairs.extend(stated.statements().map(|stating| (excluding, stating)));
                }
            }
        }
        if excluders.is_empty() {
            return Ok(());
        }
        let mut contents: BTreeMap<ClaimId, &ClaimContent> = BTreeMap::new();
        for claim in claims {
            budget.checkpoint()?;
            contents.insert(claim.id(), claim.content());
        }
        for (excluding, stating) in pairs {
            budget.checkpoint()?;
            if let (Some(excluder), Some(statement)) =
                (contents.get(&excluding), contents.get(&stating))
                && ranking.decides(excluder, statement)
            {
                self.outranking.insert((excluding, stating));
            }
        }
        for (source, excluding) in excluders {
            budget.checkpoint()?;
            if let Some(excluder) = contents.get(&excluding) {
                self.against_report
                    .insert(excluding, ranking.against_report(excluder, source));
            }
        }
        Ok(())
    }

    /// Whether the claim `excluding` decides against the claim `stating`.
    pub(in crate::query) fn outranks(&self, excluding: ClaimId, stating: ClaimId) -> bool {
        self.outranking.contains(&(excluding, stating))
    }

    /// Builds the lookups by address over everything added.
    fn index(&mut self) {
        self.claimed = IntervalIndex::new(
            self.coverage
                .iter()
                .flat_map(|(&entry, coverage)| {
                    coverage
                        .bodies
                        .iter()
                        .flatten()
                        .map(move |&(start, length)| Interval {
                            start,
                            end_exclusive: VirtualAddress::new(start.get().saturating_add(length)),
                            entry,
                        })
                })
                .collect(),
        );
        self.by_destination = self
            .references
            .keys()
            .map(|&(source, destination)| (destination, source))
            .collect();
    }

    /// The ranges of every claimed body.
    pub(in crate::query) const fn claimed(&self) -> &IntervalIndex {
        &self.claimed
    }

    /// The ends and statements of the claimed references of `source`, those that state a reference.
    pub(in crate::query) fn stated_from(
        &self,
        source: StageAddress,
    ) -> impl Iterator<Item = (StageAddress, StageAddress)> + '_ {
        self.references
            .range((source, StageAddress::FileImage(FileOffset::new(0)))..)
            .take_while(move |((from, _), _)| *from == source)
            .filter(|(_, statements)| statements.states_a_reference())
            .map(|(&ends, _)| ends)
    }

    /// The sources of the claimed references to `destination`, those that state a reference.
    pub(in crate::query) fn stated_to(
        &self,
        destination: StageAddress,
    ) -> impl Iterator<Item = StageAddress> + '_ {
        self.by_destination
            .range((destination, StageAddress::FileImage(FileOffset::new(0)))..)
            .take_while(move |(to, _)| *to == destination)
            .filter(move |&&(to, source)| {
                self.references
                    .get(&(source, to))
                    .is_some_and(ReferenceStatements::states_a_reference)
            })
            .map(|&(_, source)| source)
    }

    fn add_set(
        &mut self,
        image: &LoadedImage,
        source: StageAddress,
        relation: CrossReferenceKind,
        targets: &SetValue<StageAddress>,
        switch_case: bool,
    ) {
        let mut included = BTreeSet::new();
        for member in targets.entries() {
            let destination = AddressPlacement::runtime_stage(image, *member.member());
            if matches!(
                member.membership(),
                ScalarValue::Resolved { support } if *support.value() == Membership::Included
            ) {
                included.insert(destination);
            }
            let statements = self.add((source, destination), relation, member.membership());
            statements.switch_case |= switch_case;
        }
        if !targets.closed_by().is_empty() {
            self.closures
                .entry((source, relation))
                .or_default()
                .push(Closure {
                    members: included,
                    claims: targets.closed_by().to_vec(),
                });
        }
    }

    fn add(
        &mut self,
        ends: (StageAddress, StageAddress),
        relation: CrossReferenceKind,
        membership: &ScalarValue<Membership>,
    ) -> &mut ReferenceStatements {
        let entry = self.references.entry(ends).or_default();
        match membership {
            ScalarValue::Resolved { support } => {
                let statements = entry.relations.entry(relation).or_default();
                let claims = support.claims().iter().copied();
                match support.value() {
                    Membership::Included => statements.stating.extend(claims),
                    Membership::Excluded => statements.excluding.extend(claims),
                }
            }
            ScalarValue::Unresolved { candidates } => {
                let statements = entry.relations.entry(relation).or_default();
                for candidate in candidates {
                    let claims = candidate.claims().iter().copied();
                    if *candidate.value() == Membership::Included {
                        statements.tied_inclusions.extend(claims.clone());
                    }
                    statements.contested.extend(claims);
                }
            }
            ScalarValue::Absent => {}
        }
        entry
    }

    fn add_coverage(
        &mut self,
        image: &LoadedImage,
        entry: VirtualAddress,
        body: &ScalarValue<FunctionBody>,
    ) {
        let (candidates, tied): (Vec<_>, bool) = match body {
            ScalarValue::Resolved { support } => (vec![support], false),
            ScalarValue::Unresolved { candidates } => (candidates.iter().collect(), true),
            ScalarValue::Absent => return,
        };
        let coverage = self.coverage.entry(entry).or_default();
        coverage.tied |= tied;
        for candidate in candidates {
            coverage.claims.extend(candidate.claims().iter().copied());
            let ranges = candidate
                .value()
                .ranges()
                .filter_map(|range| {
                    AddressPlacement::locate(image, range.start())
                        .0
                        .map(|start| (start, range.length()))
                })
                .collect();
            coverage.bodies.insert(ranges);
        }
    }

    /// Claims of the closed sets of `source` and `relation` that leave `destination` out.
    pub(in crate::query) fn closed_out(
        &self,
        source: StageAddress,
        relation: CrossReferenceKind,
        destination: Option<StageAddress>,
    ) -> impl Iterator<Item = ClaimId> + '_ {
        self.closures
            .get(&(source, relation))
            .into_iter()
            .flatten()
            .filter(move |closure| {
                destination.is_none_or(|found| !closure.members.contains(&found))
            })
            .flat_map(|closure| closure.claims.iter().copied())
    }

    /// Entries holding `address`, each with its support and the claims that state its coverage.
    ///
    /// Claimed coverage replaces the report's blocks of an entry; a contested one keeps both.
    pub(in crate::query) fn holding(
        &self,
        report_entries: &[VirtualAddress],
        address: VirtualAddress,
    ) -> Vec<(VirtualAddress, RowSupport, Vec<ClaimId>)> {
        let mut entries: BTreeSet<_> = report_entries.iter().copied().collect();
        entries.extend(self.claimed.holding(address).map(|interval| interval.entry));
        entries
            .into_iter()
            .filter_map(|entry| {
                let Some(coverage) = self.coverage.get(&entry) else {
                    return Some((entry, RowSupport::ReportCandidate, Vec::new()));
                };
                let support = coverage.support();
                let held = coverage.holds(address)
                    || (support == RowSupport::Contested && report_entries.contains(&entry));
                held.then(|| (entry, support, coverage.claims.iter().copied().collect()))
            })
            .collect()
    }
}
