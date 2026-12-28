use super::{review_changes::ReviewChanges, snapshot_read::read_owned_arbitration_snapshot};
use crate::tables::read_conflict;
use crate::{ConflictChange, ConflictReviewRequest, JournalError};
use precision_attribution::TrackedAttribution;
use precision_claims::{ConflictAcknowledgement, ConflictResolutionAction, ExaminedAnalysis};
use precision_clock::Clock;
use precision_project_format::ConflictFile;
use precision_resource_bounds::{ResourceBound, ResourceBounds};
use precision_store::StoreRead;
use std::collections::BTreeMap;
use std::ops::ControlFlow;
use std::sync::Arc;

/// Validated review changes over exactly the supplied append transaction's pre-image.
///
/// `open_snapshot_reader` opens a reader of the committed state that `reader` started from, before the first
/// write of its transaction; it is called only for a non-empty request list.
pub(super) fn edited_reviews<R: StoreRead + Send + Sync + 'static>(
    reader: &impl StoreRead,
    open_snapshot_reader: impl FnOnce() -> Result<R, JournalError>,
    requests: &[ConflictReviewRequest],
    attribution: &TrackedAttribution,
    bounds: &ResourceBounds,
    clock: Arc<dyn Clock>,
    supported: &precision_project_format::FormatVersion,
) -> Result<ControlFlow<(), ReviewChanges>, JournalError> {
    if requests.is_empty() {
        return Ok(ControlFlow::Continue(ReviewChanges::default()));
    }
    let ControlFlow::Continue(snapshot) =
        read_owned_arbitration_snapshot(open_snapshot_reader()?, bounds, clock, supported)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    changes_for_snapshot(reader, &snapshot, requests, attribution, bounds)
}

/// Builds the pending changes from the one snapshot that the append transaction opened.
pub(super) fn changes_for_snapshot(
    reader: &impl StoreRead,
    snapshot: &crate::ArbitrationSnapshot,
    requests: &[ConflictReviewRequest],
    attribution: &TrackedAttribution,
    bounds: &ResourceBounds,
) -> Result<ControlFlow<(), ReviewChanges>, JournalError> {
    // Resolve against the whole pre-image, but admit files only for the conflicts this append reviews.
    let ControlFlow::Continue(review_conflicts) = snapshot
        .conflict_evidence(super::evidence_file_mode::EvidenceFileMode::Include, |id| {
            requests.iter().any(|request| request.conflict().id() == id)
        })?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let conflicts: BTreeMap<_, _> = review_conflicts
        .into_iter()
        .map(|evidence| (evidence.conflict().id(), evidence))
        .collect();
    let mut changes = ReviewChanges::default();
    let mut retained: BTreeMap<_, (ConflictFile, Vec<ConflictAcknowledgement>)> = BTreeMap::new();
    for request in requests {
        let id = request.conflict().id();
        let Some(current) = conflicts.get(&id) else {
            if historical_repeat(reader, request, attribution, bounds)? {
                continue;
            }
            return Err(JournalError::UnknownConflict { conflict: id });
        };
        if !snapshot.matches_review_request(current.analysis(), request.analysis()) {
            return Err(JournalError::ConflictReviewAnalysisChanged {
                conflict: id,
                expected: request.analysis().cloned().map(Box::new),
                actual: current.analysis().cloned().map(Box::new),
            });
        }
        if current.conflict() != request.conflict() || current.policy() != request.policy() {
            return Err(JournalError::ConflictReviewChanged { conflict: id });
        }
        let review = ConflictAcknowledgement::builder()
            .conflict(current.conflict().clone())
            .policy(current.policy().clone())
            .claims(current.claims().to_vec())
            .reviewed_by(attribution.clone())
            .maybe_resolution(request.resolution().cloned())
            .maybe_analysis(current.analysis().cloned())
            .build()
            .map_err(|source| JournalError::ConflictReviewEvidence(Box::new(source).into()))?;
        let held = match retained.entry(id) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                let before = read_conflict(reader, id, bounds)?;
                let reviews = before.acknowledgements().to_vec();
                entry.insert((before, reviews))
            }
        };
        let revision = current
            .review_revision()
            .map_err(crate::DerivedError::from)?;
        let mut repeated = false;
        for original in &held.1 {
            if original.reviewed_by() == attribution
                && repeats_resolution(original.resolution(), review.resolution(), bounds)?
                && precision_project_format::ConflictReviewRevision::of_acknowledgement(original)
                    .map_err(crate::DerivedError::from)?
                    == revision
            {
                repeated = true;
                break;
            }
        }
        if repeated {
            continue;
        }
        let record =
            precision_project_format::encode_record(&review).map_err(crate::DerivedError::from)?;
        bounds
            .check(ResourceBound::ProjectRecordSize, record.len() as u64)
            .map_err(|source| JournalError::ConflictReviewRecordTooLarge {
                conflict: id,
                source,
            })?;
        changes.include_action(&review);
        changes.include_evidence(current.evidence_files());
        held.1.push(review);
    }
    for (id, (before, reviews)) in retained {
        let after = ConflictFile::new(id, reviews)?;
        if after != before {
            changes
                .conflicts
                .push(ConflictChange::between(&before, &after));
        }
    }
    Ok(ControlFlow::Continue(changes))
}

fn historical_repeat(
    reader: &impl StoreRead,
    request: &ConflictReviewRequest,
    attribution: &TrackedAttribution,
    bounds: &ResourceBounds,
) -> Result<bool, JournalError> {
    if request.resolution().is_none() {
        return Ok(false);
    }
    let retained = read_conflict(reader, request.conflict().id(), bounds)?;
    let Some(original) = retained.acknowledgements().iter().find(|review| {
        review.conflict() == request.conflict()
            && review.policy() == request.policy()
            && review.reviewed_by() == attribution
            && ExaminedAnalysis::same_optional_evidence(review.analysis(), request.analysis())
    }) else {
        return Ok(false);
    };
    let offered = ConflictAcknowledgement::builder()
        .conflict(request.conflict().clone())
        .policy(request.policy().clone())
        .claims(original.claims().to_vec())
        .reviewed_by(attribution.clone())
        .maybe_resolution(request.resolution().cloned())
        .maybe_analysis(original.analysis().cloned())
        .build()
        .map_err(|source| JournalError::ConflictReviewEvidence(Box::new(source).into()))?;
    Ok(retained.acknowledgements().contains(&offered))
}

/// Whether a recorded resolution repeats the offered one, under the shared repeat rule of precision-claims.
fn repeats_resolution(
    retained: Option<&ConflictResolutionAction>,
    offered: Option<&ConflictResolutionAction>,
    bounds: &precision_resource_bounds::ResourceBounds,
) -> Result<bool, JournalError> {
    match (retained, offered) {
        (Some(retained), Some(offered)) => {
            precision_claims::resolution_repeats(offered, retained, bounds).map_err(|source| {
                JournalError::ResolutionComparison {
                    source: Box::new(source).into(),
                }
            })
        }
        (None, None) => Ok(true),
        (Some(_), None) | (None, Some(_)) => Ok(false),
    }
}
