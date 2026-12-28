use std::collections::{BTreeMap, BTreeSet};

use precision_binary_model::{StageAddress, VirtualAddress};
use precision_claims::CrossReferenceKind;
use precision_pass_host::{PassBudget, PassStop};

use super::overlay::{ClaimOverlay, ReferenceStatements, RelationStatements, ReportStanding};
use super::report_index::ReportReference;
use super::{
    AddressPlacement, InstructionStanding, QueryView, ReferenceKind, ReferenceRow, References,
    RelationSupport, RowSupport,
};

#[cfg(test)]
mod tests;

/// Which end of a reference the queried address is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReferenceEnd {
    /// The references that reach the address.
    Destination,
    /// The references the address makes.
    Source,
}

/// The order key of a row: its source and then its destination.
pub type ReferenceKey = (StageAddress, Option<StageAddress>);

/// Which page of the references of an address a query asks for.
#[derive(Debug, Clone, Copy, bon::Builder)]
pub struct ReferencePage {
    /// The queried address, in the stage it is written in.
    pub address: StageAddress,
    /// Which end of the references it is.
    pub end: ReferenceEnd,
    /// Last key of the previous page.
    pub after: Option<ReferenceKey>,
    /// Most rows of the page.
    pub limit: usize,
}

impl QueryView {
    /// One page of the references of an address, ordered by source and then destination.
    ///
    /// One source and one destination are one row, whatever number of operands and claims name them.
    ///
    /// # Errors
    ///
    /// The stop of the query's budget.
    pub fn references(
        &self,
        page: ReferencePage,
        budget: &PassBudget<'_>,
    ) -> Result<References, PassStop> {
        let (runtime, placement) = AddressPlacement::locate(self.image(), page.address);
        let queried = runtime.map_or(page.address, StageAddress::RuntimeImage);
        let overlay = self.overlay(budget)?;
        let index = self.report().index();
        let recorded: Vec<ReportReference> = match (page.end, runtime) {
            (ReferenceEnd::Destination, Some(runtime)) => index.to_destination(runtime).collect(),
            (ReferenceEnd::Source, Some(runtime)) => index.of_source(runtime).to_vec(),
            (_, None) => Vec::new(),
        };
        let mut keys = BTreeMap::new();
        for reference in recorded {
            budget.checkpoint()?;
            let key = (
                StageAddress::RuntimeImage(reference.source),
                reference.destination.map(StageAddress::RuntimeImage),
            );
            keys.insert(key, Some(reference));
        }
        for (&(source, destination), statements) in &overlay.references {
            budget.checkpoint()?;
            let asked = match page.end {
                ReferenceEnd::Destination => destination == queried,
                ReferenceEnd::Source => source == queried,
            };
            if asked && statements.states_a_reference() {
                keys.entry((source, Some(destination))).or_insert(None);
            }
        }
        let rows = keys
            .into_iter()
            .filter(|(key, _)| page.after.is_none_or(|last| *key > last))
            .take(page.limit)
            .map(|(key, reference)| {
                budget.checkpoint()?;
                Ok(self.row(&overlay, key, reference))
            })
            .collect::<Result<Vec<_>, PassStop>>()?
            .into_iter()
            .flatten()
            .collect();
        let source_standing = match page.end {
            ReferenceEnd::Destination => None,
            ReferenceEnd::Source => {
                Some(runtime.map_or(InstructionStanding::NotDecoded, |address| {
                    self.instruction_standing(address)
                }))
            }
        };
        Ok(References {
            address: runtime,
            placement,
            source_standing,
            rows,
        })
    }

    fn row(
        &self,
        overlay: &ClaimOverlay,
        (source, destination): ReferenceKey,
        reference: Option<ReportReference>,
    ) -> Option<ReferenceRow> {
        let (kind, relations) = described(overlay, (source, destination), reference)?;
        let containing_functions = match source {
            StageAddress::RuntimeImage(address) => overlay
                .holding(&self.report().index().holding(address), address)
                .into_iter()
                .map(|(entry, _, _)| entry)
                .collect::<Vec<VirtualAddress>>(),
            StageAddress::FileImage(_) => Vec::new(),
        };
        Some(ReferenceRow {
            source,
            destination,
            kind,
            relations,
            containing_functions,
        })
    }

    /// The rows of the references the instruction at `source` makes, in destination order.
    ///
    /// The value of a row is what the report records of it, `None` for a row claims alone state.
    pub(super) fn keys_of_source(
        &self,
        overlay: &ClaimOverlay,
        source: VirtualAddress,
    ) -> BTreeMap<ReferenceKey, Option<ReportReference>> {
        let mut keys: BTreeMap<_, _> = self
            .report()
            .index()
            .of_source(source)
            .iter()
            .map(|&reference| {
                let key = (
                    StageAddress::RuntimeImage(reference.source),
                    reference.destination.map(StageAddress::RuntimeImage),
                );
                (key, Some(reference))
            })
            .collect();
        for (from, destination) in overlay.stated_from(StageAddress::RuntimeImage(source)) {
            keys.entry((from, Some(destination))).or_insert(None);
        }
        keys
    }
}

/// The kind of the row of `key` and what supports each of its relations; `None` for a key that is no row.
pub(super) fn described(
    overlay: &ClaimOverlay,
    (source, destination): ReferenceKey,
    reference: Option<ReportReference>,
) -> Option<(ReferenceKind, Vec<RelationSupport>)> {
    let statements =
        destination.and_then(|destination| overlay.references.get(&(source, destination)));
    let kind = reference
        .map(ReportReference::kind)
        .or_else(|| statements.and_then(claimed_kind))?;
    Some((
        kind,
        relations(overlay, (source, destination), reference, statements),
    ))
}

/// The kind of a row the report does not record.
fn claimed_kind(statements: &ReferenceStatements) -> Option<ReferenceKind> {
    if statements.switch_case {
        return Some(ReferenceKind::SwitchCase);
    }
    statements
        .relations
        .iter()
        .find(|(_, stated)| !stated.stating.is_empty() || !stated.contested.is_empty())
        .map(|(&relation, _)| ReferenceKind::claimed(relation))
}

/// What supports each relation the report records or a claim speaks of.
///
/// An exclusion decides when its claim outranks every statement of the relation, whichever fact or stage each
/// was decided at, and no statement refutes it as a closed set.
/// A direct transfer the report decoded is such a statement, whether or not the native analysis is selected.
/// An exclusion that does not decide contests the relation, as a tie does, and both sides are cited.
fn relations(
    overlay: &ClaimOverlay,
    (source, destination): ReferenceKey,
    reference: Option<ReportReference>,
    statements: Option<&ReferenceStatements>,
) -> Vec<RelationSupport> {
    let names: BTreeSet<CrossReferenceKind> = reference
        .into_iter()
        .flat_map(ReportReference::relations)
        .chain(
            statements
                .into_iter()
                .flat_map(|found| found.relations.keys().copied()),
        )
        .collect();
    let through_slot = reference.is_some_and(ReportReference::is_through_slot);
    let decoded = reference.and_then(ReportReference::direct_relation);
    names
        .into_iter()
        .map(|relation| {
            let stated = statements.and_then(|found| found.relations.get(&relation));
            let mut excluding: BTreeSet<_> = stated
                .into_iter()
                .flat_map(|found| found.excluding.iter().copied())
                .collect();
            // A closed set lists where a transfer goes, never the slot a transfer reads its pointer from.
            if !through_slot || relation == CrossReferenceKind::Data {
                excluding.extend(overlay.closed_out(source, relation, destination));
            }
            let against_report = |claim: &_| {
                (decoded == Some(relation))
                    .then(|| overlay.against_report.get(claim))
                    .flatten()
            };
            excluding.retain(|claim| against_report(claim) != Some(&ReportStanding::Refuted));
            let contested = stated.map(|found| &found.contested);
            let stating = stated.map(|found| &found.stating);
            let statements: Vec<_> = stated
                .into_iter()
                .flat_map(RelationStatements::statements)
                .collect();
            let excluded = excluding.iter().any(|&excluder| {
                (decoded != Some(relation)
                    || against_report(&excluder) == Some(&ReportStanding::Excludes))
                    && statements
                        .iter()
                        .all(|&statement| overlay.outranks(excluder, statement))
            });
            let support = if excluded {
                RowSupport::Excluded
            } else if !excluding.is_empty() || contested.is_some_and(|claims| !claims.is_empty()) {
                RowSupport::Contested
            } else if stating.is_some_and(|claims| !claims.is_empty()) {
                RowSupport::Claimed
            } else {
                RowSupport::ReportCandidate
            };
            let claims: BTreeSet<_> = stating
                .into_iter()
                .chain(contested)
                .flatten()
                .copied()
                .collect();
            RelationSupport {
                relation,
                support,
                claims: claims.into_iter().collect(),
                excluding_claims: excluding.into_iter().collect(),
            }
        })
        .collect()
}
