//! Confirmation of a candidate baseline: the selection and the derived state of one append.
//!
//! Two requests establish a new baseline for a namespace whose output cannot be taken as current: a drift
//! confirmation accepts an output that differs from the confirmed one, a recovery confirmation accepts the candidate
//! of a namespace that has no trusted baseline. Both are attributed, both re-attribute the selection to whoever
//! confirms, and both move the namespace to current support in the append that carries them.

use precision_claims::{NamespaceId, SelectedAnalysis, SelectedAnalysisSet};
use precision_project_format::{FormatVersion, ProjectManifest};
use precision_resource_bounds::ResourceBounds;
use precision_store::StoreRead;

use crate::derived::{
    CatalogNamespace, DerivedCatalog, DerivedError, NamespaceEvidenceMemo, NamespaceState,
    PendingCause, advance, baseline_is_lost, confirmed_parts, read_catalog_view,
};
use crate::{AppendRequest, JournalError, ManifestEdit, RecoveryConfirmation};

/// The manifest edit and the derived change one append makes for its baseline confirmations.
#[derive(Debug, Default)]
pub(super) struct BaselineConfirmation {
    /// Replaces the selection of each confirmed namespace with the request's attribution.
    pub(super) manifest_edits: Vec<ManifestEdit>,
    /// The catalogue before and after the confirmed namespaces leave pending; `None` when none did.
    pub(super) derived: Option<(DerivedCatalog, DerivedCatalog)>,
    /// The namespaces whose baseline loss record the append clears: the recovered ones.
    pub(super) recovered: Vec<NamespaceId>,
}

/// What a recovery confirmation does to the namespace it names.
enum RecoveryStep {
    /// The namespace already holds the confirmed baseline the request names: a repeat that changes nothing.
    Repeat,
    /// The namespace holds the candidate the request names: it becomes current.
    Confirm,
}

/// Plans the baseline confirmations of `request` over the committed state that `reader` reads.
///
/// A namespace already current is a repeat and contributes nothing: for a drift confirmation any current
/// namespace, for a recovery confirmation only one whose confirmed baseline is the candidate the request names. A
/// namespace in another state, or that no selection names, is refused with the state it holds.
///
/// # Errors
///
/// [`DerivedError::NotPendingDrift`] and [`DerivedError::NotPendingRecovery`] for a confirmed namespace that cannot
/// be confirmed, [`DerivedError::RecoveryCandidateChanged`] and [`DerivedError::RecoveryEvidenceChanged`] for a
/// recovery bound to another candidate, and the errors of the store and of the catalogue.
pub(super) fn plan_baseline_confirmations(
    reader: &impl StoreRead,
    request: &AppendRequest,
    bounds: &ResourceBounds,
    supported: &FormatVersion,
) -> Result<std::ops::ControlFlow<(), BaselineConfirmation>, JournalError> {
    let drifted = request.drift_confirmations();
    let recoveries = request.recovery_confirmations();
    if drifted.is_empty() && recoveries.is_empty() {
        return Ok(std::ops::ControlFlow::Continue(
            BaselineConfirmation::default(),
        ));
    }
    let manifest = crate::tables::read_manifest(reader, bounds, supported)?;
    let named: Vec<NamespaceId> = drifted
        .iter()
        .copied()
        .chain(recoveries.iter().map(RecoveryConfirmation::namespace))
        .collect();
    let std::ops::ControlFlow::Continue(read) = read_catalog_view(
        reader,
        &confirmed_parts(&manifest, &named, bounds),
        manifest.selected_analysis_set(),
        bounds,
    )?
    else {
        return Ok(std::ops::ControlFlow::Break(()));
    };
    let before = read.catalog;
    let mut after = before.clone();
    let mut changed = confirm_drifts(&before, &mut after, &manifest, drifted)?;
    let recovered = confirm_recoveries(reader, &before, &mut after, &manifest, recoveries)?;
    changed.extend(&recovered);
    if changed.is_empty() {
        return Ok(std::ops::ControlFlow::Continue(
            BaselineConfirmation::default(),
        ));
    }
    advance(&mut after)?;
    let selections = manifest
        .selected_analysis()
        .iter()
        .map(|selection| {
            if changed.contains(&selection.namespace) {
                SelectedAnalysis::builder()
                    .namespace(selection.namespace)
                    .request(selection.request.clone())
                    .selected_by(request.attribution().clone())
                    .build()
            } else {
                selection.clone()
            }
        })
        .collect();
    let selections = SelectedAnalysisSet::new(selections).map_err(DerivedError::from)?;
    Ok(std::ops::ControlFlow::Continue(BaselineConfirmation {
        manifest_edits: vec![ManifestEdit::set_selected_analysis(selections)],
        derived: Some((before, after)),
        recovered,
    }))
}

/// Moves each namespace pending drift to current support in `after`, returning the namespaces that moved.
fn confirm_drifts(
    before: &DerivedCatalog,
    after: &mut DerivedCatalog,
    manifest: &ProjectManifest,
    drifted: &[NamespaceId],
) -> Result<Vec<NamespaceId>, JournalError> {
    let mut changed = Vec::new();
    for namespace in drifted {
        let held = held_by(before, *namespace, drift_refusal)?;
        if *held.state() == NamespaceState::Current {
            continue;
        }
        if !matches!(
            held.state(),
            NamespaceState::Pending {
                cause: PendingCause::Drift { .. }
            }
        ) {
            return Err(drift_refusal(*namespace, &format!("{:?}", held.state())));
        }
        require_selected(manifest, *namespace, drift_refusal)?;
        let observed = held.content_digest();
        let entry = after
            .namespaces
            .get_mut(namespace)
            .ok_or_else(|| drift_refusal(*namespace, "absent"))?;
        entry.set_confirmed_content_digest(observed);
        entry.set_state(NamespaceState::Current);
        changed.push(*namespace);
    }
    Ok(changed)
}

/// Moves each candidate without a baseline to current support in `after`, bound to the candidate and evidence the
/// request names, returning the namespaces that moved.
fn confirm_recoveries(
    reader: &impl StoreRead,
    before: &DerivedCatalog,
    after: &mut DerivedCatalog,
    manifest: &ProjectManifest,
    recoveries: &[RecoveryConfirmation],
) -> Result<Vec<NamespaceId>, JournalError> {
    let mut recovered = Vec::new();
    for confirmation in recoveries {
        let namespace = confirmation.namespace();
        let held = held_by(before, namespace, recovery_refusal)?;
        if matches!(
            recovery_step(reader, namespace, held, confirmation)?,
            RecoveryStep::Repeat
        ) {
            continue;
        }
        require_selected(manifest, namespace, recovery_refusal)?;
        let entry = after
            .namespaces
            .get_mut(&namespace)
            .ok_or_else(|| recovery_refusal(namespace, "absent"))?;
        entry.set_confirmed_content_digest(confirmation.candidate());
        entry.set_state(NamespaceState::Current);
        recovered.push(namespace);
    }
    Ok(recovered)
}

/// Checks a recovery confirmation against the namespace it names.
///
/// # Errors
///
/// [`DerivedError::NotPendingRecovery`] for a namespace in another state,
/// [`DerivedError::RecoveryCandidateChanged`] and [`DerivedError::RecoveryEvidenceChanged`] for a binding that is not
/// the one the namespace holds.
fn recovery_step(
    reader: &impl StoreRead,
    namespace: NamespaceId,
    held: &CatalogNamespace,
    confirmation: &RecoveryConfirmation,
) -> Result<RecoveryStep, JournalError> {
    let changed = |held_candidate| DerivedError::RecoveryCandidateChanged {
        namespace,
        requested: confirmation.candidate(),
        held: Box::new(held_candidate),
    };
    match held.state() {
        NamespaceState::Current => {
            if baseline_is_lost(reader, namespace)? {
                return Err(recovery_refusal(namespace, &format!("{:?}", held.state())));
            }
            let confirmed = held
                .confirmed_content_digest()
                .ok_or_else(|| recovery_refusal(namespace, "confirmed baseline unavailable"))?;
            if confirmed != confirmation.candidate() {
                return Err(changed(confirmed).into());
            }
            if held.evidence().map(NamespaceEvidenceMemo::address) != Some(confirmation.evidence())
            {
                return Err(DerivedError::RecoveryEvidenceChanged { namespace }.into());
            }
            Ok(RecoveryStep::Repeat)
        }
        NamespaceState::Pending {
            cause:
                PendingCause::BaselineUnavailable {
                    candidate,
                    evidence,
                },
        } => {
            if *candidate != confirmation.candidate() {
                return Err(changed(*candidate).into());
            }
            if *evidence != confirmation.evidence() {
                return Err(DerivedError::RecoveryEvidenceChanged { namespace }.into());
            }
            Ok(RecoveryStep::Confirm)
        }
        pending @ NamespaceState::Pending { .. } => {
            Err(recovery_refusal(namespace, &format!("{pending:?}")))
        }
    }
}

/// The namespace the catalogue holds, or the refusal of its kind naming it absent.
fn held_by(
    catalog: &DerivedCatalog,
    namespace: NamespaceId,
    refusal: fn(NamespaceId, &str) -> JournalError,
) -> Result<&CatalogNamespace, JournalError> {
    catalog
        .namespaces
        .get(&namespace)
        .ok_or_else(|| refusal(namespace, "absent"))
}

/// Refuses a confirmation of a namespace that no selection names, with the refusal of its kind.
fn require_selected(
    manifest: &ProjectManifest,
    namespace: NamespaceId,
    refusal: fn(NamespaceId, &str) -> JournalError,
) -> Result<(), JournalError> {
    if manifest
        .selected_analysis()
        .iter()
        .any(|selection| selection.namespace == namespace)
    {
        Ok(())
    } else {
        Err(refusal(namespace, "not selected"))
    }
}

/// The refusal of a drift confirmation that names a namespace which cannot be confirmed, with the state it holds.
fn drift_refusal(namespace: NamespaceId, state: &str) -> JournalError {
    DerivedError::NotPendingDrift {
        namespace,
        state: state.to_owned(),
    }
    .into()
}

/// The refusal of a recovery confirmation that names a namespace which cannot be confirmed, with the state it holds.
fn recovery_refusal(namespace: NamespaceId, state: &str) -> JournalError {
    DerivedError::NotPendingRecovery {
        namespace,
        state: state.to_owned(),
    }
    .into()
}
