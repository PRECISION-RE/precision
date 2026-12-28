use precision_attribution::{AttributionRecord, DecisionOrigin, TrackedAttribution};
use precision_claims::{ConflictAcknowledgement, ConflictId, ConflictResolutionAction};
use precision_journal::{ConflictReviewRequest, CurrentConflictEvidence, JournalError};
use precision_project_format::ConflictReviewRevision;
use precision_resource_bounds::ResourceBounds;
use precision_store::Store;
use precision_version_control::VersionControl;
use std::ops::ControlFlow;

use super::Operations;
use crate::decisions::resolution_action;
use crate::{ChangeReceipt, ConflictResolutionChoice, OperationError};

impl<S: Store, V: VersionControl> Operations<S, V> {
    /// Applies a human action atomically with its complete original reviewed evidence.
    /// A nested source stop returns `ControlFlow::Break` without a receipt.
    ///
    /// Exact retained action repeats preserve journal state after the current conflict disappears.
    /// Remaining structural constraints are independently computed.
    ///
    /// # Errors
    /// [`OperationError::ConflictRequiresHuman`] for LLM-origin requests.
    /// [`OperationError::ConflictRevisionChanged`] for changed current evidence.
    /// [`JournalError::UnknownConflict`] for unmatched history or concurrent removal.
    /// Typed choice, assertion, journal and project errors retain their causes.
    pub fn resolve_conflict(
        &self,
        conflict: ConflictId,
        expected: ConflictReviewRevision,
        choice: ConflictResolutionChoice,
        who: &AttributionRecord,
    ) -> Result<ControlFlow<(), ChangeReceipt>, OperationError> {
        if super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if who.decision_origin() != DecisionOrigin::Human {
            return Err(OperationError::ConflictRequiresHuman);
        }
        let tracked = self.tracked(who);
        let ControlFlow::Continue(snapshot) = self.project.journal().conflict_snapshot()? else {
            return Ok(ControlFlow::Break(()));
        };
        let ControlFlow::Continue(current) =
            snapshot.arbitration().conflict_for_resolution(conflict)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let (evidence, action) = if let Some(current) = current {
            let found = current.review_revision()?;
            if found != expected {
                return Err(OperationError::ConflictRevisionChanged {
                    conflict,
                    expected,
                    found,
                });
            }
            let action = resolution_action(choice, &current, who, &tracked, &self.bounds)?;
            (current, action)
        } else {
            if let Some(position) = snapshot
                .refusals()
                .iter()
                .position(|refusal| refusal.conflict() == conflict)
            {
                return Err(snapshot
                    .into_refusals()
                    .swap_remove(position)
                    .into_error()
                    .into());
            }
            let mut candidates = Vec::new();
            for review in snapshot
                .files()
                .iter()
                .filter(|file| file.conflict() == conflict)
                .flat_map(precision_project_format::ConflictFile::acknowledgements)
            {
                let revision = ConflictReviewRevision::of_acknowledgement(review)?;
                if revision == expected {
                    let evidence = CurrentConflictEvidence::builder()
                        .conflict(review.conflict().clone())
                        .policy(review.policy().clone())
                        .claims(review.claims().to_vec())
                        .maybe_analysis(review.analysis().cloned())
                        .build();
                    candidates.push((evidence, review));
                }
            }
            if candidates.is_empty() {
                return Err(JournalError::UnknownConflict { conflict }.into());
            }
            paired_evidence(conflict, &choice, &candidates, who, &tracked, &self.bounds)?
        };
        if let ConflictResolutionAction::Claims { claims } = &action {
            for claim in claims {
                self.validate_subject(claim.content().element())?;
            }
        }
        let request = ConflictReviewRequest::builder()
            .conflict(evidence.conflict().clone())
            .policy(evidence.policy().clone())
            .resolution(action)
            .maybe_analysis(evidence.analysis().cloned())
            .build();
        let ControlFlow::Continue(outcome) = self.project.commit_changes_on_view(
            tracked,
            Vec::new(),
            Vec::new(),
            vec![request],
            Some(snapshot.arbitration().revision()),
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        self.change_receipt(None, outcome)
            .map(ControlFlow::Continue)
    }
}

/// Pairs the rebuilt evidence with the historical review whose recorded resolution the choice repeats.
///
/// Every candidate shares the expected revision, so none is the evidence by position alone. A candidate
/// pairs its own evidence with its own review: the first one whose review the tracked reviewer made and
/// whose recorded resolution the choice repeats keeps its evidence and that recorded action, since the
/// recorded action embeds the analysis of its review. Without a repeat, the last candidate's action stands.
fn paired_evidence(
    conflict: ConflictId,
    choice: &ConflictResolutionChoice,
    candidates: &[(CurrentConflictEvidence, &ConflictAcknowledgement)],
    who: &AttributionRecord,
    tracked: &TrackedAttribution,
    bounds: &ResourceBounds,
) -> Result<(CurrentConflictEvidence, ConflictResolutionAction), OperationError> {
    let mut last = None;
    for (evidence, review) in candidates {
        let action = resolution_action(choice.clone(), evidence, who, tracked, bounds)?;
        if review.reviewed_by() == tracked
            && let Some(retained) = review.resolution()
            && precision_claims::resolution_repeats(&action, retained, bounds)?
        {
            return Ok((evidence.clone(), retained.clone()));
        }
        last = Some((evidence.clone(), action));
    }
    last.ok_or(OperationError::from(JournalError::UnknownConflict {
        conflict,
    }))
}
