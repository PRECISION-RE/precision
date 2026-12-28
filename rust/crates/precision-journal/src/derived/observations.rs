use super::catalog_namespace::not_loaded;
use super::{DerivedCatalog, DerivedError, NamespaceState, exceeded_limit, projection_entry};
use precision_binary_model::InputIdentity;
use precision_claims::{
    Claim, FactKey, NamespaceId, ReadObservation, ReadSelector, Resolution, resolve,
};
use precision_project_format::{EntityFile, ProjectManifest, encode_identity};
use precision_resource_bounds::ResourceBounds;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

mod enumeration_witness;
mod selection_witness;
mod witness_checkpoint;

#[cfg(test)]
mod tests;

/// Claims of the current arbitration view: the canonical entity claims and the claims of selected current namespaces.
///
/// A selected current namespace that left its claims in the store because `bounds` hold it out of the view supports
/// nothing.
///
/// # Errors
///
/// [`DerivedError::ItemsNotLoaded`] when a selected current namespace left its claims in the store although no bound
/// holds it out.
pub(crate) fn current_claims(
    manifest: &ProjectManifest,
    entities: &[EntityFile],
    catalog: &DerivedCatalog,
    bounds: &ResourceBounds,
) -> Result<Vec<Claim>, DerivedError> {
    let mut claims: BTreeMap<_, _> = entities
        .iter()
        .flat_map(EntityFile::claims)
        .filter(|claim| !claim.content().source().is_reproducible_analysis())
        .map(|claim| (claim.id(), claim.clone()))
        .collect();
    for selection in manifest.selected_analysis() {
        if catalog.state(selection.namespace) != Some(&NamespaceState::Current) {
            continue;
        }
        let Some(held) = catalog.namespaces.get(&selection.namespace) else {
            continue;
        };
        match held.claims() {
            Some(held_claims) => {
                for claim in held_claims {
                    claims.entry(claim.id()).or_insert_with(|| claim.clone());
                }
            }
            // Held out of the view by a lowered bound: it supports nothing until a writer persists the hold.
            None if exceeded_limit(held.header(), bounds).is_some() => {}
            None => return Err(not_loaded(selection.namespace, "claims")),
        }
    }
    Ok(claims.into_values().collect())
}

/// Resolution of the current arbitration view.
/// # Errors
///
/// The refusals of [`current_claims`].
pub(crate) fn resolve_catalog(
    manifest: &ProjectManifest,
    entities: &[EntityFile],
    catalog: &DerivedCatalog,
    bounds: &ResourceBounds,
) -> Result<Resolution, DerivedError> {
    Ok(resolve(
        &current_claims(manifest, entities, catalog, bounds)?,
        manifest.policy(),
        manifest.inputs(),
    ))
}

pub(crate) fn observe(
    selector: &ReadSelector,
    manifest: &ProjectManifest,
    resolution: &Resolution,
    catalog: &DerivedCatalog,
) -> Result<ReadObservation, DerivedError> {
    let encoded = match selector {
        ReadSelector::Fact { fact } => encode_identity(
            &resolution
                .fact(fact)
                .map(precision_claims::ResolvedFact::value),
        )?,
        ReadSelector::Enumeration { input, stage, kind } => {
            let values: Vec<_> = resolution
                .facts()
                .iter()
                .filter(|fact| matches_selector(fact.fact(), *input, *stage, *kind))
                .map(|fact| (fact.fact(), fact.value()))
                .collect();
            encode_identity(&values)?
        }
        ReadSelector::Unmapped {
            input,
            address,
            mapping,
            kind,
        } => encode_identity(&(input, address, mapping, kind))?,
        ReadSelector::Upstream { namespace } => {
            encode_identity(&upstream_witness(*namespace, catalog))?
        }
        ReadSelector::Selection => encode_identity(&selection_witness(manifest))?,
        ReadSelector::Policy => encode_identity(manifest.policy())?,
    };
    Ok(ReadObservation::builder()
        .selector(selector.clone())
        .witness(InputIdentity::of_content(&encoded))
        .build())
}

/// Hashes a witness without materializing its canonical identity bytes.
///
/// The caller admits retained observation storage before invoking this function.
pub(crate) fn observe_checked(
    selector: &ReadSelector,
    manifest: &ProjectManifest,
    resolution: &precision_claims::ScopedResolvedFacts<
        '_,
        '_,
        '_,
        precision_pass_host::PassContext,
    >,
    catalog: &DerivedCatalog,
    memory: &precision_resource_bounds::ScopedMemory<'_, precision_pass_host::PassContext>,
) -> Result<std::ops::ControlFlow<(), ReadObservation>, crate::JournalError> {
    use super::storage::hash_value_checked;
    if projection_entry()?.is_break() {
        return Ok(std::ops::ControlFlow::Break(()));
    }
    let context = memory.admission();
    let mut checkpoint = || {
        context
            .checkpoint()
            .map_err(DerivedError::from)
            .map_err(crate::JournalError::from)
    };
    checkpoint()?;
    let scope_bytes = match selector {
        ReadSelector::Enumeration { .. } => {
            size_of::<enumeration_witness::EnumerationWitness<'_>>()
        }
        ReadSelector::Selection => size_of::<selection_witness::SelectionWitness<'_>>(),
        _ => 0,
    };
    let scope_bytes = if scope_bytes == 0 {
        0
    } else {
        scope_bytes
            + size_of::<witness_checkpoint::WitnessCheckpoint<'_>>()
            + size_of::<precision_wire_model::TypedFailureCapture>()
            + size_of::<
                Result<
                    std::ops::ControlFlow<(), InputIdentity>,
                    precision_wire_model::TypedFailureBoundaryError<crate::JournalError>,
                >,
            >()
    };
    let frame_bytes = scope_bytes
        + size_of::<Result<std::ops::ControlFlow<(), InputIdentity>, crate::JournalError>>();
    let _frame = memory
        .reserve(frame_bytes as u64)
        .map_err(DerivedError::from)?;
    let witness = match selector {
        ReadSelector::Fact { fact } => hash_value_checked(
            &resolution
                .fact(fact, &mut checkpoint)?
                .map(precision_claims::ScopedResolvedFact::value),
            memory,
            &mut checkpoint,
        )?,
        ReadSelector::Enumeration { input, stage, kind } => {
            checked_witness_scope(context, |guard| {
                let view = enumeration_witness::EnumerationWitness {
                    resolution,
                    input: *input,
                    stage: *stage,
                    kind: *kind,
                    checkpoint: guard,
                };
                hash_value_checked(&view, memory, &mut checkpoint)
            })?
        }
        ReadSelector::Unmapped {
            input,
            address,
            mapping,
            kind,
        } => hash_value_checked(&(input, address, mapping, kind), memory, &mut checkpoint)?,
        ReadSelector::Upstream { namespace } => hash_value_checked(
            &(
                *namespace,
                catalog.state(*namespace),
                catalog.content_digest(*namespace),
            ),
            memory,
            &mut checkpoint,
        )?,
        ReadSelector::Selection => checked_witness_scope(context, |guard| {
            let view = selection_witness::SelectionWitness {
                manifest,
                checkpoint: guard,
            };
            hash_value_checked(&view, memory, &mut checkpoint)
        })?,
        ReadSelector::Policy => hash_value_checked(manifest.policy(), memory, &mut checkpoint)?,
    };
    let std::ops::ControlFlow::Continue(witness) = witness else {
        return Ok(std::ops::ControlFlow::Break(()));
    };
    Ok(std::ops::ControlFlow::Continue(
        ReadObservation::builder()
            .selector(selector.clone())
            .witness(witness)
            .build(),
    ))
}

fn checked_witness_scope(
    context: &precision_pass_host::PassContext,
    run: impl FnOnce(
        &witness_checkpoint::WitnessCheckpoint<'_>,
    ) -> Result<std::ops::ControlFlow<(), InputIdentity>, crate::JournalError>,
) -> Result<std::ops::ControlFlow<(), InputIdentity>, crate::JournalError> {
    if projection_entry()?.is_break() {
        return Ok(std::ops::ControlFlow::Break(()));
    }
    precision_wire_model::with_typed_failure_scope(|capture| {
        let guard = witness_checkpoint::WitnessCheckpoint {
            context,
            capture,
            stopped: RefCell::new(None),
        };
        let result = run(&guard);
        match guard.stopped.into_inner() {
            Some(cause) => Err(cause),
            None => {
                if projection_entry()?.is_break() {
                    Ok(std::ops::ControlFlow::Break(()))
                } else {
                    result
                }
            }
        }
    })
    .map_err(|error| match error {
        precision_wire_model::TypedFailureBoundaryError::Operation(cause) => cause,
        precision_wire_model::TypedFailureBoundaryError::Unreported => {
            DerivedError::UnreportedWitnessStop.into()
        }
    })
}

pub(crate) fn matches_selector(
    fact: FactKey,
    input: Option<InputIdentity>,
    stage: Option<precision_binary_model::ImageStage>,
    kind: precision_claims::FactKind,
) -> bool {
    fact.kind() == kind
        && input.is_none_or(|input| fact.element().input() == Some(input))
        && stage.is_none_or(|stage| {
            fact.element()
                .address()
                .is_some_and(|address| address.stage() == stage)
        })
}

/// Complete semantic `ClaimId` ownership among the namespaces whose claims the catalogue holds.
pub(crate) fn owners(
    catalog: &DerivedCatalog,
) -> BTreeMap<precision_claims::ClaimId, BTreeSet<NamespaceId>> {
    let mut owners = BTreeMap::<_, BTreeSet<_>>::new();
    for (namespace, held) in &catalog.namespaces {
        for claim in held.claims.loaded().into_iter().flatten() {
            owners.entry(claim.id()).or_default().insert(*namespace);
        }
    }
    owners
}

/// Selection witness: each selected namespace with its request, with nobody's attribution.
///
/// Who selected an analysis changes nothing an analysis reads, so reselecting the same analysis under another
/// attribution leaves the witness, and every certificate that holds it, as it was.
fn selection_witness(
    manifest: &ProjectManifest,
) -> Vec<(NamespaceId, &precision_claims::AnalysisRequest)> {
    manifest
        .selected_analysis()
        .iter()
        .map(|selection| (selection.namespace, &selection.request))
        .collect()
}

/// Upstream witness: the semantic namespace, its state and the digest of its content, with no realisation or view.
///
/// A namespace absent from the catalog witnesses as absent. The digest is the header's, which names the same item rows.
fn upstream_witness(
    namespace: NamespaceId,
    catalog: &DerivedCatalog,
) -> (NamespaceId, Option<NamespaceState>, Option<InputIdentity>) {
    (
        namespace,
        catalog.state(namespace).cloned(),
        catalog.content_digest(namespace),
    )
}
