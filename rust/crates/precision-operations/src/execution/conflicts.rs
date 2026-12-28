use super::Operations;
use crate::{
    ChangeReceipt, ConflictAttention, ConflictDetails, ConflictReviewState, CurrentConflict,
    OperationError, ReviewedConflict,
};
use precision_attribution::{AttributionRecord, DecisionOrigin};
use precision_claims::{ConflictAcknowledgement, ConflictId};
use precision_journal::{ConflictReviewRequest, CurrentConflictEvidence, JournalError};
use precision_project_format::ConflictReviewRevision;
use precision_store::Store;
use precision_version_control::VersionControl;
use std::collections::BTreeMap;
use std::ops::ControlFlow;

impl<S: Store, V: VersionControl> Operations<S, V> {
    /// Complete current conflicts and retained reviews from one coherent project snapshot.
    /// A nested source stop returns `ControlFlow::Break` without conflict details.
    ///
    /// # Errors
    /// Journal errors for unreadable evidence and history, or canonical revision encoding errors.
    pub fn conflict_details(
        &self,
    ) -> Result<ControlFlow<(), Vec<ConflictDetails>>, OperationError> {
        let ControlFlow::Continue(snapshot) = self.project.journal().conflict_snapshot()? else {
            return Ok(ControlFlow::Break(()));
        };
        let mut entries: BTreeMap<
            ConflictId,
            (
                Option<CurrentConflictEvidence>,
                Vec<ConflictAcknowledgement>,
            ),
        > = BTreeMap::new();
        let mut history_refusals: BTreeMap<ConflictId, OperationError> = BTreeMap::new();
        let ControlFlow::Continue(current) = snapshot.arbitration().current_conflicts()? else {
            return Ok(ControlFlow::Break(()));
        };
        for evidence in current {
            entries.insert(evidence.conflict().id(), (Some(evidence), Vec::new()));
        }
        for file in snapshot.files() {
            entries
                .entry(file.conflict())
                .or_default()
                .1
                .extend_from_slice(file.acknowledgements());
        }
        for refusal in snapshot.into_refusals() {
            entries.entry(refusal.conflict()).or_default();
            history_refusals.insert(refusal.conflict(), refusal.into_error().into());
        }
        let details = entries
            .into_iter()
            .map(|(id, (evidence, history))| {
                let history_refusal = history_refusals.remove(&id);
                let current_revision = evidence
                    .as_ref()
                    .map(CurrentConflictEvidence::review_revision)
                    .transpose()?;
                let reviews: Vec<_> = history
                    .into_iter()
                    .map(|acknowledgement| {
                        let revision =
                            ConflictReviewRevision::of_acknowledgement(&acknowledgement)?;
                        let state = if Some(revision) == current_revision {
                            ConflictReviewState::Current
                        } else {
                            ConflictReviewState::Superseded
                        };
                        Ok(ReviewedConflict::builder()
                            .acknowledgement(acknowledgement)
                            .revision(revision)
                            .state(state)
                            .build())
                    })
                    .collect::<Result<_, OperationError>>()?;
                let attention = if reviews
                    .iter()
                    .any(|review| review.state() == ConflictReviewState::Current)
                {
                    ConflictAttention::Acknowledged
                } else {
                    ConflictAttention::Open
                };
                let current = evidence.zip(current_revision).map(|(evidence, revision)| {
                    CurrentConflict::builder()
                        .evidence(evidence)
                        .revision(revision)
                        .attention(attention)
                        .build()
                });
                Ok(ConflictDetails::builder()
                    .id(id)
                    .maybe_current(current)
                    .reviews(reviews)
                    .maybe_history_refusal(history_refusal)
                    .build())
            })
            .collect::<Result<_, OperationError>>()?;
        Ok(ControlFlow::Continue(details))
    }

    /// Retains a human acknowledgement after exact caller revision and transactional evidence checks.
    /// A nested source stop returns `ControlFlow::Break` without a receipt.
    ///
    /// # Errors
    /// [`OperationError::ConflictRequiresHuman`] for LLM-origin requests.
    /// [`OperationError::ConflictRevisionChanged`] for stale reviewed evidence.
    /// [`JournalError::UnknownConflict`] for absent current evidence and durable project errors.
    pub fn acknowledge_conflict(
        &self,
        conflict: ConflictId,
        expected: ConflictReviewRevision,
        who: &AttributionRecord,
    ) -> Result<ControlFlow<(), ChangeReceipt>, OperationError> {
        if super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if who.decision_origin() != DecisionOrigin::Human {
            return Err(OperationError::ConflictRequiresHuman);
        }
        let ControlFlow::Continue(snapshot) = self.project.journal().arbitration_snapshot()? else {
            return Ok(ControlFlow::Break(()));
        };
        let ControlFlow::Continue(current) = snapshot.current_conflict(conflict)? else {
            return Ok(ControlFlow::Break(()));
        };
        let current = current.ok_or(JournalError::UnknownConflict { conflict })?;
        let found = current.review_revision()?;
        if found != expected {
            return Err(OperationError::ConflictRevisionChanged {
                conflict,
                expected,
                found,
            });
        }
        let request = ConflictReviewRequest::builder()
            .conflict(current.conflict().clone())
            .policy(current.policy().clone())
            .maybe_analysis(current.analysis().cloned())
            .build();
        let ControlFlow::Continue(outcome) = self.project.commit_changes_on_view(
            self.tracked(who),
            Vec::new(),
            Vec::new(),
            vec![request],
            Some(snapshot.revision()),
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        self.change_receipt(None, outcome)
            .map(ControlFlow::Continue)
    }
}
