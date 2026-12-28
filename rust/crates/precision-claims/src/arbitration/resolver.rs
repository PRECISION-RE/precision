use super::call_target_resolver::resolve_call_targets;
use super::reference_resolver::resolve_references;
use super::switch_resolver::{resolve_switch_layout, resolve_switch_targets};
use std::collections::BTreeMap;

use precision_binary_model::InputIdentity;

use super::assessed_claim::AssessedClaim;
use super::boundary_resolver::resolve_boundaries;
use super::comment_resolver::resolve_comments;
use super::name_resolver::resolve_names;
use super::no_return_resolver::resolve_no_return;
use super::resolution::Resolution;
use super::resolved_fact::ResolvedFact;
use crate::claims::{Claim, ClaimId, ClaimStatus};
use crate::facts::{FactKey, FactKind};
use crate::policies::Policy;

/// Computes the effective value of every fact slot the `claims` are about.
///
/// This is a pure function of the claims taken as a set, the `policy` and the inputs under analysis: the
/// order of the claims and their repetition change nothing, and a claim given twice with two statuses
/// counts as retracted.
///
/// A claim about an element of an input that is not among `analysed` is inapplicable and takes no part in
/// the ranking; the facts of one input never compete with the facts of another.
/// Arbitration places every claim and removes none. A human decision is never displaced by an
/// automatic source, and a tie the evidence cannot break leaves the value unresolved.
#[must_use]
pub fn resolve(claims: &[Claim], policy: &Policy, analysed: &[InputIdentity]) -> Resolution {
    match resolve_checked(claims, policy, analysed, &mut || {
        Ok::<_, std::convert::Infallible>(())
    }) {
        Ok(resolution) => resolution,
        Err(never) => match never {},
    }
}

/// [`resolve`] under the caller's `checkpoint`, asked before each claim is read, before it is assessed and before
/// each fact slot is arbitrated.
///
/// # Errors
///
/// The first refusal of `checkpoint`.
pub fn resolve_checked<E>(
    claims: &[Claim],
    policy: &Policy,
    analysed: &[InputIdentity],
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<Resolution, E> {
    let mut unique: BTreeMap<ClaimId, (&Claim, ClaimStatus)> = BTreeMap::new();
    for claim in claims {
        checkpoint()?;
        let entry = unique.entry(claim.id()).or_insert((claim, claim.status()));
        entry.1 = entry.1.max(claim.status());
    }
    let mut by_fact: BTreeMap<FactKey, Vec<(&Claim, ClaimStatus)>> = BTreeMap::new();
    for (claim, status) in unique.into_values() {
        by_fact
            .entry(claim.content().fact())
            .or_default()
            .push((claim, status));
    }

    let mut assessed_by_fact: BTreeMap<FactKey, Vec<AssessedClaim<'_>>> = BTreeMap::new();
    for (fact, group) in by_fact {
        let mut assessed = Vec::with_capacity(group.len());
        for (claim, status) in group {
            checkpoint()?;
            assessed.push(
                AssessedClaim::builder()
                    .claim(claim)
                    .status(status)
                    .policy(policy)
                    .analysed(analysed)
                    .build(),
            );
        }
        assessed_by_fact.insert(fact, assessed);
    }
    let empty_types = super::typing::TypeContext::default();
    let mut definitions = BTreeMap::new();
    for (&fact, assessed) in &assessed_by_fact {
        checkpoint()?;
        if fact.kind() == FactKind::DataType
            && fact.element().type_id().is_some()
            && matches!(
                fact.component(),
                Some(crate::FactComponent::TypeShape {} | crate::FactComponent::TypeSize {})
            )
        {
            definitions.insert(
                fact,
                super::typing::resolve_data_type(fact, assessed, analysed, &empty_types),
            );
        }
    }
    let types = super::typing::TypeContext::collect(
        definitions
            .iter()
            .map(|(&fact, resolved)| (fact, &resolved.value)),
    );
    let mut facts = Vec::with_capacity(assessed_by_fact.len());
    let mut conflicts = Vec::new();
    for (fact, assessed) in assessed_by_fact {
        checkpoint()?;
        let resolved = if let Some(definition) = definitions.remove(&fact) {
            definition
        } else {
            match fact.kind() {
                FactKind::DataType => {
                    super::typing::resolve_data_type(fact, &assessed, analysed, &types)
                }
                FactKind::Prototype => {
                    super::typing::resolve_prototype(fact, &assessed, analysed, &types)
                }
                FactKind::Name => resolve_names(fact, &assessed),
                FactKind::Comment => resolve_comments(&assessed),
                FactKind::NoReturn => resolve_no_return(fact, &assessed),
                FactKind::FunctionBoundaries => resolve_boundaries(fact, &assessed),
                FactKind::CallTargets => resolve_call_targets(fact, &assessed),
                FactKind::CrossReferences => resolve_references(fact, &assessed),
                FactKind::SwitchLayout => resolve_switch_layout(fact, &assessed),
                FactKind::SwitchTargets => resolve_switch_targets(fact, &assessed),
                FactKind::CallingConvention => {
                    super::convention_resolver::resolve_convention(fact, &assessed)
                }
            }
        };
        conflicts.extend(resolved.conflicts);
        facts.push(
            ResolvedFact::builder()
                .fact(fact)
                .value(resolved.value)
                .standings(resolved.standings)
                .build(),
        );
    }
    conflicts.extend(super::boundary_consistency::boundary_conflicts(&facts));
    conflicts.extend(super::layout::layout_conflicts(&facts));
    conflicts.extend(super::typing::prototype_conflicts(&facts));
    conflicts.sort_by_key(super::conflict::Conflict::id);
    Ok(Resolution::builder()
        .facts(facts)
        .conflicts(conflicts)
        .build())
}
