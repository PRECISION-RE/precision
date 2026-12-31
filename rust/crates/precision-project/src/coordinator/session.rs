use precision_attribution::TrackedAttribution;
use precision_binary_model::InputIdentity;
use precision_claims::{NamespaceId, Policy, PolicyOverride, Resolution, SourceActivationOverride};
use precision_journal::{
    AppendOutcome, AppendRequest, ConflictReviewRequest, EntityEdit, ManifestEdit,
    RecoveryConfirmation, Sequence,
};
use precision_store::Store;
use precision_version_control::VersionControl;
use std::convert::Infallible;
use std::ops::ControlFlow;

use super::baseline_confirmations::BaselineConfirmations;
use super::project::Project;
use crate::error::ProjectError;

impl<S: Store, V: VersionControl> Project<S, V> {
    /// Appends an edit of claims to the journal on the revision the branch is on, and materializes it.
    /// A nested source stop returns `ControlFlow::Break` before an entry is committed.
    ///
    /// # Errors
    ///
    /// [`ProjectError::Journal`] with the errors of [`precision_journal::Journal::append`].
    pub fn append(
        &self,
        attribution: TrackedAttribution,
        edits: Vec<EntityEdit>,
    ) -> Result<ControlFlow<(), AppendOutcome>, ProjectError> {
        self.commit_changes(attribution, edits, Vec::new(), Vec::new())
    }

    /// Replaces the arbitration policy of the project.
    /// A nested source stop returns `ControlFlow::Break` before an entry is committed.
    ///
    /// The change is an entry of the journal like an edit of claims: attributed, durable before the manifest file
    /// changes, undone by [`Project::revert`] and committed by the checkpoint of its attribution.
    ///
    /// # Errors
    ///
    /// [`ProjectError::Journal`] with the errors of [`precision_journal::Journal::append`].
    pub fn set_policy(
        &self,
        policy: Policy,
        attribution: TrackedAttribution,
    ) -> Result<ControlFlow<(), AppendOutcome>, ProjectError> {
        self.commit_changes(
            attribution,
            Vec::new(),
            vec![ManifestEdit::set_policy(policy)],
            Vec::new(),
        )
    }

    /// Retains one policy override in the attributed durable manifest journal.
    /// A nested source stop returns `ControlFlow::Break` before an entry is committed.
    ///
    /// # Errors
    /// [`ProjectError::Journal`] when policy validation or the durable edit fails.
    pub fn override_policy(
        &self,
        entry: PolicyOverride,
        attribution: TrackedAttribution,
    ) -> Result<ControlFlow<(), AppendOutcome>, ProjectError> {
        self.commit_changes(
            attribution,
            Vec::new(),
            vec![ManifestEdit::override_policy(entry)],
            Vec::new(),
        )
    }

    /// Retains one source control in the attributed durable manifest journal.
    /// A nested source stop returns `ControlFlow::Break` before an entry is committed.
    ///
    /// # Errors
    /// [`ProjectError::Journal`] when canonical admission or the durable edit fails.
    pub fn override_source_activation(
        &self,
        entry: SourceActivationOverride,
        attribution: TrackedAttribution,
    ) -> Result<ControlFlow<(), AppendOutcome>, ProjectError> {
        self.commit_changes(
            attribution,
            Vec::new(),
            vec![ManifestEdit::override_source_activation(entry)],
            Vec::new(),
        )
    }

    /// Adds an input to the inputs the project analyses; the facts of an input the project does not analyse take
    /// no part in the resolution.
    /// A nested source stop returns `ControlFlow::Break` before an entry is committed.
    ///
    /// The change is an entry of the journal like an edit of claims.
    ///
    /// # Errors
    ///
    /// [`ProjectError::Journal`] with the errors of [`precision_journal::Journal::append`].
    pub fn add_input(
        &self,
        input: InputIdentity,
        attribution: TrackedAttribution,
    ) -> Result<ControlFlow<(), AppendOutcome>, ProjectError> {
        self.commit_changes(
            attribution,
            Vec::new(),
            vec![ManifestEdit::add_input(input)],
            Vec::new(),
        )
    }

    /// Writes every recorded entry that is not yet in the tree, oldest first.
    ///
    /// A command that changes the project does this itself.
    /// A publication, which records nothing in the tree, calls this first.
    ///
    /// # Errors
    ///
    /// [`ProjectError::Journal`] with the errors of [`precision_journal::Journal::write_pending`].
    pub fn write_pending(&self) -> Result<Vec<Sequence>, ProjectError> {
        let _turn = Self::lock(&self.writing);
        let before = self.journal.materialized_through()?;
        let written = self.journal.write_pending(self.current_base()?.as_ref());
        self.note_written_since(before);
        Ok(written?)
    }

    /// An entry that reached the tree starts the idle interval, also when the command that wrote it then failed.
    fn note_written_since(&self, before: Sequence) {
        // A journal that cannot be read any more has no checkpoint left to schedule.
        if self
            .journal
            .materialized_through()
            .is_ok_and(|through| through > before)
        {
            *Self::lock(&self.last_change) = Some(self.clock.now());
        }
    }

    /// Appends the inverse of the entry `target`, attributed to whoever reverts it.
    /// A nested source stop returns `ControlFlow::Break` before an entry is committed.
    ///
    /// # Errors
    ///
    /// [`ProjectError::Journal`] with the errors of [`precision_journal::Journal::revert`], including the typed
    /// conflict when a file changed since.
    pub fn revert(
        &self,
        target: Sequence,
        attribution: TrackedAttribution,
    ) -> Result<ControlFlow<(), AppendOutcome>, ProjectError> {
        match self.revert_chosen(attribution, || Ok::<_, Infallible>(target))? {
            Ok(outcome) => Ok(outcome),
            Err(never) => match never {},
        }
    }

    /// Appends the inverse of the entry that `choose` names, chosen under the lock that makes the revert.
    /// A nested source stop returns `ControlFlow::Break` before an entry is committed.
    ///
    /// `choose` reads the journal and changes nothing.
    /// Its refusal is the inner error.
    ///
    /// # Errors
    ///
    /// The errors of [`Project::revert`].
    pub fn revert_chosen<E>(
        &self,
        attribution: TrackedAttribution,
        choose: impl FnOnce() -> Result<Sequence, E>,
    ) -> Result<Result<ControlFlow<(), AppendOutcome>, E>, ProjectError> {
        if super::projection_entry::projection_entry()?.is_break() {
            return Ok(Ok(ControlFlow::Break(())));
        }
        let _turn = Self::lock(&self.writing);
        let before = self.journal.materialized_through()?;
        let chosen = self
            .journal
            .revert_chosen(self.current_base()?, attribution, choose);
        self.note_written_since(before);
        Ok(chosen?)
    }

    /// The effective value of every fact slot, from the claims of the project, the inputs it analyses and the
    /// arbitration policy of its manifest.
    /// A nested source stop returns `ControlFlow::Break` without a resolution.
    ///
    /// # Errors
    ///
    /// [`ProjectError::Journal`] when the files or the manifest of the journal cannot be read.
    pub fn resolution(&self) -> Result<ControlFlow<(), Resolution>, ProjectError> {
        Ok(self
            .journal
            .arbitration_snapshot()?
            .map_continue(|snapshot| snapshot.resolution()))
    }

    /// Writes what is recorded and not yet in the tree, when nothing stands in its way any more.
    ///
    /// The tick of a session calls this: no program is waited for, and a later tick tries again.
    /// Nothing is written while a git operation is in progress.
    ///
    /// # Errors
    ///
    /// [`ProjectError::Journal`] with the errors of [`precision_journal::Journal::write_pending_if_free`],
    /// which name the entry that stays pending and why.
    pub fn write_pending_if_free(&self) -> Result<Vec<Sequence>, ProjectError> {
        if self.journal.materialized_through()? >= self.journal.last_sequence()? {
            return Ok(Vec::new());
        }
        let _turn = Self::lock(&self.writing);
        if self.version_control.operation_in_progress()?.is_some() {
            return Ok(Vec::new());
        }
        let before = self.journal.materialized_through()?;
        let written = self
            .journal
            .write_pending_if_free(self.current_base()?.as_ref());
        self.note_written_since(before);
        Ok(written?)
    }

    /// Retains an attributed review and applies its checked action in one journal transaction.
    /// A nested source stop returns `ControlFlow::Break` before an entry is committed.
    ///
    /// # Errors
    /// [`ProjectError::Journal`] for absent or changed evidence and durable admission failures.
    pub fn review_conflict(
        &self,
        review: ConflictReviewRequest,
        attribution: TrackedAttribution,
    ) -> Result<ControlFlow<(), AppendOutcome>, ProjectError> {
        self.commit_changes(attribution, Vec::new(), Vec::new(), vec![review])
    }

    fn commit_changes(
        &self,
        attribution: TrackedAttribution,
        edits: Vec<EntityEdit>,
        manifest_edits: Vec<ManifestEdit>,
        reviews: Vec<ConflictReviewRequest>,
    ) -> Result<ControlFlow<(), AppendOutcome>, ProjectError> {
        self.commit_changes_on_view(attribution, edits, manifest_edits, reviews, None)
    }

    /// Attributed canonical changes admitted against an optional complete examined view.
    /// A nested source stop returns `ControlFlow::Break` before an entry is committed.
    ///
    /// # Errors
    /// Changed view, canonical admission or durable project failure.
    pub fn commit_changes_on_view(
        &self,
        attribution: TrackedAttribution,
        edits: Vec<EntityEdit>,
        manifest_edits: Vec<ManifestEdit>,
        reviews: Vec<ConflictReviewRequest>,
        expected: Option<precision_journal::AnalysisRevision>,
    ) -> Result<ControlFlow<(), AppendOutcome>, ProjectError> {
        self.commit_on_view(
            attribution,
            edits,
            manifest_edits,
            reviews,
            BaselineConfirmations::default(),
            expected,
        )
    }

    /// Confirms the drifted output of `namespace` as its new baseline, at the examined view.
    /// A nested source stop returns `ControlFlow::Break` before an entry is committed.
    ///
    /// # Errors
    /// The refusals of the journal append, including a namespace that is not pending drift.
    pub fn confirm_drift_on_view(
        &self,
        attribution: TrackedAttribution,
        namespace: NamespaceId,
        expected: precision_journal::AnalysisRevision,
    ) -> Result<ControlFlow<(), AppendOutcome>, ProjectError> {
        self.commit_on_view(
            attribution,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            BaselineConfirmations {
                drifted: vec![namespace],
                ..BaselineConfirmations::default()
            },
            Some(expected),
        )
    }

    /// Confirms the candidate output of a namespace without a baseline as its new baseline, at the examined view.
    /// A nested source stop returns `ControlFlow::Break` before an entry is committed.
    ///
    /// # Errors
    /// The refusals of the journal append, including a namespace that holds no candidate, or another candidate or
    /// evidence than the confirmation names.
    pub fn confirm_recovery_on_view(
        &self,
        attribution: TrackedAttribution,
        confirmation: RecoveryConfirmation,
        expected: precision_journal::AnalysisRevision,
    ) -> Result<ControlFlow<(), AppendOutcome>, ProjectError> {
        self.commit_on_view(
            attribution,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            BaselineConfirmations {
                recovered: vec![confirmation],
                ..BaselineConfirmations::default()
            },
            Some(expected),
        )
    }

    /// Appends one request built on the current base, under the writing lock.
    fn commit_on_view(
        &self,
        attribution: TrackedAttribution,
        edits: Vec<EntityEdit>,
        manifest_edits: Vec<ManifestEdit>,
        reviews: Vec<ConflictReviewRequest>,
        confirmations: BaselineConfirmations,
        expected: Option<precision_journal::AnalysisRevision>,
    ) -> Result<ControlFlow<(), AppendOutcome>, ProjectError> {
        if super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _turn = Self::lock(&self.writing);
        let request = AppendRequest::builder()
            .maybe_base(self.current_base()?)
            .attribution(attribution)
            .edits(edits)
            .manifest_edits(manifest_edits)
            .reviews(reviews)
            .drift_confirmations(confirmations.drifted)
            .recovery_confirmations(confirmations.recovered)
            .maybe_expected_analysis_revision(expected)
            .build();
        let before = self.journal.materialized_through()?;
        let appended = self.journal.append(&request);
        self.note_written_since(before);
        Ok(appended?)
    }
}
