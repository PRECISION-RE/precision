use std::collections::BTreeMap;
use std::convert::Infallible;
use std::ops::ControlFlow;
use std::sync::Arc;

use precision_attribution::TrackedAttribution;
use precision_claims::{Claim, ClaimId, ClaimOwner, ClaimStatus, Element, FactValue, NameRole};
use precision_project_format::{
    EntityFile, EntityPath, HeldFileWait, ProjectFile, ProjectManifest, check_replaceable,
};
use precision_resource_bounds::ResourceBounds;
use precision_store::{Store, StoreRead, StoreWriter};

use super::baseline_confirmation::plan_baseline_confirmations;
use super::changed_file::changed_files;
use super::draft::Draft;
use super::journal::Journal;
use super::{review_changes::ReviewChanges, reviews::edited_reviews};
#[cfg(feature = "fault-injection")]
use crate::constants::JOURNAL_COMMITTED_BEFORE_MATERIALIZATION;
use crate::constants::MATERIALIZED_KEY;
use crate::derived::{CatalogWrite, WriteIntent, with_catalog_changes};
use crate::digest::ContentDigest;
use crate::entry::{
    ConflictChange, EntityChange, JournalEntry, ManifestChange, MergeReviewChange, OperationKind,
};
use crate::error::{JournalError, PreImageDivergence};
use crate::numbering::Sequence;
use crate::outcome::AppendOutcome;
use crate::request::{AppendRequest, ClaimEdit, ManifestEdit};
use crate::revision::RevisionName;
use crate::tables::{
    add_evidence, last_sequence, read_conflict, read_entity, read_entry, read_manifest,
    read_merge_review, read_watermark, write_conflict, write_entity, write_entry, write_manifest,
    write_merge_review, write_watermark,
};

impl<S: Store> Journal<S> {
    /// Appends the edits of `request` as one entry, then materializes its files.
    ///
    /// The edits are applied to the current files and to the current manifest inside the transaction that appends
    /// the entry. An edit that leaves every file as it was appends nothing. When the call returns `Committed`, the entry is durable and
    /// its files are in the tree.
    /// A nested source stop returns `ControlFlow::Break` before committing an entry.
    ///
    /// # Errors
    ///
    /// [`JournalError::UnknownClaim`] for a retraction of a claim the file does not hold,
    /// [`JournalError::ClaimNotOwned`] for an owned retraction with a different recorded owner,
    /// [`JournalError::UnknownConflict`] for an absent reviewed conflict,
    /// [`JournalError::ConflictReviewChanged`] for changed review evidence or policy,
    /// [`JournalError::CommitUncertain`] when the commit fails (the entry may be durable; reopen the project),
    /// [`JournalError::Unwritten`] when the entry is recorded and a file cannot be written, with the cause:
    /// a file that another program holds, or one that changed since the entry was made.
    /// [`JournalError::Unconfirmed`] when the entry is recorded and written and the store does not confirm it.
    /// [`JournalError::PendingEntry`] when an earlier entry still cannot be written, so this one is not recorded.
    /// The errors of the store.
    /// [`JournalError::AnalysisViewChanged`] preserves both stamps for a changed examined view.
    pub fn append(
        &self,
        request: &AppendRequest,
    ) -> Result<ControlFlow<(), AppendOutcome>, JournalError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let started = self.clock.now();
        let _turn = Self::lock(&self.sequencer);
        let mut wait = HeldFileWait::default();
        self.write_pending_in_turn(request.base(), &mut wait)?;
        let writer = self.writer_for_mutation()?;
        if let Some(expected) = request.expected_analysis_revision() {
            let reader = self.read_before_mutation(&writer)?;
            let ControlFlow::Continue(actual) = super::snapshot_read::current_revision(
                &reader,
                &self.bounds,
                &self.format_version,
            )?
            else {
                return Ok(ControlFlow::Break(()));
            };
            if expected != actual {
                return Err(crate::AnalysisRevisionConflict::builder()
                    .expected(expected)
                    .actual(actual)
                    .build()
                    .into());
            }
        }
        let ControlFlow::Continue(confirmation) =
            plan_baseline_confirmations(&writer, request, &self.bounds, &self.format_version)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let ControlFlow::Continue(ReviewChanges {
            conflicts,
            edits,
            manifest_edits,
            evidence,
        }) = edited_reviews(
            &writer,
            || Ok(self.store.read()?),
            request.reviews(),
            request.attribution(),
            &self.bounds,
            Arc::clone(&self.clock),
            &self.format_version,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let changes = self.entity_changes(&writer, request.edits().iter().chain(&edits))?;
        let manifest = Self::edited_manifest(
            &writer,
            request
                .manifest_edits()
                .iter()
                .chain(&manifest_edits)
                .chain(&confirmation.manifest_edits),
            &self.bounds,
            &self.format_version,
        )?;
        if changes.is_empty()
            && conflicts.is_empty()
            && manifest.is_none()
            && confirmation.derived.is_none()
        {
            return Ok(ControlFlow::Continue(AppendOutcome::Unchanged));
        }
        let draft = Draft::builder()
            .maybe_base(request.base().cloned())
            .attribution(request.attribution().clone())
            .operation(OperationKind::Edit)
            .changes(changes)
            .conflicts(conflicts)
            .evidence(evidence)
            .maybe_manifest(manifest)
            .build();
        if let Some((before, after)) = &confirmation.derived {
            let ControlFlow::Continue(outcome) = with_catalog_changes(
                writer,
                CatalogWrite::builder()
                    .before(before)
                    .after(after)
                    .bounds(&self.bounds)
                    .admission(&self.bounds)
                    .intent(WriteIntent::optional())
                    .recovered(&confirmation.recovered)
                    .build(),
                &mut || super::pass_time::check(&self.bounds, self.clock.as_ref(), started),
                |writer| self.commit_entry(writer, draft, started, &mut wait),
            )?
            else {
                return Ok(ControlFlow::Break(()));
            };
            Ok(outcome)
        } else {
            self.commit_entry(writer, draft, started, &mut wait)
        }
    }

    /// The entity files `edits` change, each with its image before and after.
    fn entity_changes<'edit>(
        &self,
        reader: &impl StoreRead,
        edits: impl Iterator<Item = &'edit crate::EntityEdit>,
    ) -> Result<Vec<EntityChange>, JournalError> {
        let mut edits_by_element: BTreeMap<Element, Vec<&ClaimEdit>> = BTreeMap::new();
        for entity_edit in edits {
            edits_by_element
                .entry(entity_edit.element())
                .or_default()
                .extend(entity_edit.edits());
        }
        let mut changes = Vec::new();
        for (element, edits) in edits_by_element {
            let before = read_entity(reader, element, &self.bounds)?;
            let after = Self::apply(&before, &edits, &self.bounds)?;
            if after != before {
                changes.push(EntityChange::between(&before, &after));
            }
        }
        Ok(changes)
    }

    /// Appends the inverse of the entry `target`, attributed to whoever reverts it.
    ///
    /// Undo is the revert of an edit and redo is the revert of an undo. The revert restores the pre-image of every
    /// file the entry changed, and is refused when a file is no longer as the entry left it.
    /// A nested source stop returns `ControlFlow::Break` before committing an entry.
    ///
    /// # Errors
    ///
    /// [`JournalError::NoSuchEntry`] for an unknown entry, [`JournalError::RevertConflict`] naming the first file
    /// that changed since, and the errors of [`Journal::append`].
    pub fn revert(
        &self,
        target: Sequence,
        base: Option<RevisionName>,
        attribution: TrackedAttribution,
    ) -> Result<ControlFlow<(), AppendOutcome>, JournalError> {
        match self.revert_chosen(base, attribution, || Ok::<_, Infallible>(target))? {
            Ok(outcome) => Ok(outcome),
            Err(never) => match never {},
        }
    }

    /// Appends the inverse of the entry that `choose` names, chosen while no other change can be recorded.
    ///
    /// `choose` runs under the sequencer the revert holds, so what it reads of the journal still holds when the
    /// revert is written.
    /// It only reads: a change it asked of the journal would wait for itself.
    /// Its refusal is the inner error, and nothing is written.
    ///
    /// # Errors
    ///
    /// The errors of [`Journal::revert`].
    pub fn revert_chosen<E>(
        &self,
        base: Option<RevisionName>,
        attribution: TrackedAttribution,
        choose: impl FnOnce() -> Result<Sequence, E>,
    ) -> Result<Result<ControlFlow<(), AppendOutcome>, E>, JournalError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(Ok(ControlFlow::Break(())));
        }
        let _turn = Self::lock(&self.sequencer);
        let target = match choose() {
            Ok(target) => target,
            Err(refusal) => return Ok(Err(refusal)),
        };
        let started = self.clock.now();
        let mut wait = HeldFileWait::default();
        self.write_pending_in_turn(base.as_ref(), &mut wait)?;
        let writer = self.writer_for_mutation()?;
        let entry = read_entry(&writer, target, &self.bounds)?
            .ok_or(JournalError::NoSuchEntry { sequence: target })?;
        let mut changes = Vec::with_capacity(entry.changes().len());
        for change in entry.changes() {
            let element = change.element();
            let left = change.after_file()?;
            let current = read_entity(&writer, element, &self.bounds)?;
            if current != left {
                return Err(JournalError::RevertConflict {
                    target,
                    file: ProjectFile::Entity(EntityPath::for_element(element)),
                });
            }
            changes.push(EntityChange::between(&left, &change.before_file()?));
        }
        let mut conflicts = Vec::with_capacity(entry.conflicts().len());
        for change in entry.conflicts() {
            let left = change.after_file()?;
            if read_conflict(&writer, change.conflict(), &self.bounds)? != left {
                return Err(JournalError::RevertConflict {
                    target,
                    file: ProjectFile::Conflict(left.path()),
                });
            }
            conflicts.push(ConflictChange::between(&left, &change.before_file()?));
        }
        let mut merge_reviews = Vec::with_capacity(entry.merge_reviews().len());
        for change in entry.merge_reviews() {
            let left = change.after_file()?;
            if read_merge_review(&writer, change.record(), &self.bounds)? != left {
                return Err(JournalError::RevertConflict {
                    target,
                    file: ProjectFile::MergeReview(left.path()),
                });
            }
            merge_reviews.push(MergeReviewChange::between(&left, &change.before_file()?));
        }
        let manifest = match entry.manifest() {
            None => None,
            Some(change) => {
                let current = read_manifest(&writer, &self.bounds, &self.format_version)?;
                let expected = change
                    .after()
                    .clone()
                    .into_format(self.format_version.clone())?;
                if current != expected {
                    return Err(JournalError::RevertConflict {
                        target,
                        file: ProjectFile::Manifest,
                    });
                }
                Some(ManifestChange::between(
                    current,
                    change
                        .before()
                        .clone()
                        .into_format(self.format_version.clone())?,
                ))
            }
        };
        let draft = Draft::builder()
            .maybe_base(base)
            .attribution(attribution)
            .operation(OperationKind::Revert { of: target })
            .changes(changes)
            .conflicts(conflicts)
            .merge_reviews(merge_reviews)
            .maybe_manifest(manifest)
            .build();
        self.commit_entry(writer, draft, started, &mut wait).map(Ok)
    }

    /// Appends the entry for `draft` in `writer`, commits it, materializes it within `wait` and announces it.
    pub(super) fn commit_entry(
        &self,
        mut writer: S::Writer,
        draft: Draft,
        started: std::time::Instant,
        wait: &mut HeldFileWait,
    ) -> Result<ControlFlow<(), AppendOutcome>, JournalError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let sequence = last_sequence(&writer, &self.bounds)?
            .next()
            .ok_or(JournalError::SequenceExhausted)?;
        let entry = JournalEntry::builder()
            .sequence(sequence)
            .maybe_base(draft.base)
            .attribution(draft.attribution)
            .operation(draft.operation)
            .changes(draft.changes)
            .conflicts(draft.conflicts)
            .merge_reviews(draft.merge_reviews)
            .evidence(draft.evidence)
            .maybe_manifest(draft.manifest)
            .build();
        self.check_pre_images(&entry)?;
        write_entry(&mut writer, &entry, &self.bounds)?;
        for change in entry.changes() {
            write_entity(&mut writer, &change.after_file()?, &self.bounds)?;
        }
        for change in entry.conflicts() {
            write_conflict(&mut writer, &change.after_file()?, &self.bounds)?;
        }
        for change in entry.merge_reviews() {
            write_merge_review(&mut writer, &change.after_file()?, &self.bounds)?;
        }
        for change in entry.evidence() {
            add_evidence(&mut writer, change.address(), change.bytes())?;
        }
        if let Some(change) = entry.manifest() {
            write_manifest(&mut writer, change.after(), &self.bounds)?;
        }
        let ControlFlow::Continue(()) = super::derived_publication::reconcile_canonical(
            writer,
            &self.bounds,
            Arc::clone(&self.clock),
            &self.format_version,
            &mut || super::pass_time::check(&self.bounds, self.clock.as_ref(), started),
            |writer| {
                let checked = super::pass_time::check(&self.bounds, self.clock.as_ref(), started);
                if crate::derived::projection_entry()?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                checked?;
                writer
                    .commit()
                    .map_err(|source| JournalError::CommitUncertain {
                        sequence: Some(sequence),
                        source,
                    })?;
                Ok(ControlFlow::Continue(()))
            },
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        cut!(self, JOURNAL_COMMITTED_BEFORE_MATERIALIZATION);
        self.materialize(&entry, wait)
            .map_err(|source| Self::unwritten(sequence, source))?;
        // The entry is durable and its files are written: a failure from here on says so.
        self.mark_materialized(sequence)
            .map_err(|source| JournalError::Unconfirmed {
                sequence,
                reopen: source.requires_store_reopen(),
                source: Box::new(source).into(),
            })?;
        self.announce(&entry);
        Ok(ControlFlow::Continue(AppendOutcome::Committed { sequence }))
    }

    /// Refuses `entry` when a file it changes provably holds neither its pre-image nor its post-image, or when a
    /// file it is about to replace cannot be replaced without losing what protects it.
    ///
    /// A file that already holds its post-image is not replaced, and is not tried.
    /// A file that cannot be read within its bound is not concluded here.
    /// The entry then commits as pending, and materialization and recovery read the file again before any write.
    fn check_pre_images(&self, entry: &JournalEntry) -> Result<(), JournalError> {
        for changed in changed_files(entry)? {
            let found = match self.digest_outside(changed.file, &[changed.after]) {
                Ok(found) => found,
                Err(JournalError::PhysicalFileRead { .. }) => continue,
                Err(error) => return Err(error),
            };
            let Some(found) = found else {
                continue;
            };
            if found != changed.before {
                return Err(JournalError::PreImageDiverged(Box::new(
                    PreImageDivergence {
                        sequence: entry.sequence(),
                        file: changed.file,
                        expected: changed.before,
                        found,
                    },
                )));
            }
            // A removal gives nothing to a new file.
            if changed.after != ContentDigest::of(&[]) {
                let path = self.path_of(changed.file)?;
                check_replaceable(&path).map_err(|source| JournalError::Unreplaceable {
                    path: path.to_path_buf(),
                    source,
                })?;
            }
        }
        Ok(())
    }

    /// Records that every entry up to `sequence` is in the tree.
    pub(super) fn mark_materialized(&self, sequence: Sequence) -> Result<(), JournalError> {
        let mut writer = self.store.write()?;
        let expected = read_watermark(&writer, MATERIALIZED_KEY, &self.bounds)?
            .next()
            .ok_or(JournalError::SequenceExhausted)?;
        if sequence != expected {
            return Err(JournalError::NotMaterialized { sequence: expected });
        }
        write_watermark(&mut writer, MATERIALIZED_KEY, sequence)?;
        writer
            .commit()
            .map_err(|source| JournalError::CommitUncertain {
                sequence: None,
                source,
            })
    }

    /// The change `edits` make to the current manifest, `None` when they leave it as it is.
    pub(super) fn edited_manifest<'edit>(
        reader: &impl StoreRead,
        edits: impl IntoIterator<Item = &'edit ManifestEdit>,
        bounds: &ResourceBounds,
        supported: &precision_project_format::FormatVersion,
    ) -> Result<Option<ManifestChange>, JournalError> {
        let before = read_manifest(reader, bounds, supported)?;
        let after = edits
            .into_iter()
            .try_fold(before.clone(), |manifest: ProjectManifest, edit| {
                edit.applied_to(manifest)
            })?;
        Ok((after != before).then(|| ManifestChange::between(before, after)))
    }

    /// The file `before` after `edits` are applied in order.
    fn apply(
        before: &EntityFile,
        edits: &[&ClaimEdit],
        bounds: &ResourceBounds,
    ) -> Result<EntityFile, JournalError> {
        let element = before.element();
        let mut claims: BTreeMap<ClaimId, Claim> = before
            .claims()
            .iter()
            .map(|claim| (claim.id(), claim.clone()))
            .collect();
        for edit in edits {
            let offered = match edit {
                ClaimEdit::Assert(claim) | ClaimEdit::ReplaceOwned(claim) => Some(claim.as_ref()),
                ClaimEdit::RetractOwned { .. } | ClaimEdit::Retract(_) => None,
            };
            if let Some(claim) = offered {
                claim
                    .content()
                    .admit_dependencies(bounds)
                    .map_err(|source| JournalError::ClaimAdmission {
                        claim: claim.id(),
                        source: Box::<precision_claims::ClaimError>::new(source.into()).into(),
                    })?;
                if claim.content().decision().is_some() {
                    let record = precision_project_format::encode_record(claim)
                        .map_err(crate::DerivedError::from)?;
                    bounds
                        .check(
                            precision_resource_bounds::ResourceBound::ProjectRecordSize,
                            record.len() as u64,
                        )
                        .map_err(|source| JournalError::DecisionClaimTooLarge {
                            claim: claim.id(),
                            source,
                        })?;
                }
            }
            match edit {
                ClaimEdit::Assert(claim) => {
                    claims.insert(claim.id(), (**claim).clone());
                }
                ClaimEdit::ReplaceOwned(replacement) => {
                    let owner = ClaimOwner::of(replacement.content());
                    if replacement.status() == ClaimStatus::Active {
                        for claim in claims.values_mut() {
                            if claim.status() == ClaimStatus::Active
                                && claim.id() != replacement.id()
                                && claim.content().fact() == replacement.content().fact()
                                && owner.owns(claim.content())
                                && Self::replacement_scope(
                                    replacement.content().value(),
                                    claim.content().value(),
                                )
                            {
                                *claim = claim.clone().retracted();
                            }
                        }
                    }
                    claims.insert(replacement.id(), (**replacement).clone());
                }
                ClaimEdit::RetractOwned { id, owner } => {
                    let claim = claims.get_mut(id).ok_or(JournalError::UnknownClaim {
                        element,
                        claim: *id,
                    })?;
                    if !owner.owns(claim.content()) {
                        return Err(JournalError::ClaimNotOwned {
                            element,
                            claim: *id,
                        });
                    }
                    *claim = claim.clone().retracted();
                }
                ClaimEdit::Retract(id) => {
                    let claim = claims.get_mut(id).ok_or(JournalError::UnknownClaim {
                        element,
                        claim: *id,
                    })?;
                    *claim = claim.clone().with_status(ClaimStatus::Retracted);
                }
            }
        }
        Ok(EntityFile::builder()
            .element(element)
            .claims(claims.into_values())
            .records(before.records().to_vec())
            .build()?)
    }

    fn replacement_scope(replacement: &FactValue, previous: &FactValue) -> bool {
        match replacement {
            FactValue::Comment { .. }
            | FactValue::Name {
                role: NameRole::Alias,
                ..
            } => false,
            FactValue::Name {
                role: NameRole::Primary,
                ..
            } => {
                matches!(
                    previous,
                    FactValue::Name {
                        role: NameRole::Primary,
                        ..
                    }
                )
            }
            FactValue::CrossReferences { assertion } => {
                matches!(previous, FactValue::CrossReferences { assertion: old }
                    if old.reference() == assertion.reference())
            }
            FactValue::DataType { assertion } => {
                matches!(previous, FactValue::DataType { assertion: old }
                    if !assertion.is_constraint_only() && !old.is_constraint_only())
            }
            FactValue::Prototype { .. }
            | FactValue::CallingConvention { .. }
            | FactValue::SwitchLayout { .. }
            | FactValue::SwitchTargets { .. }
            | FactValue::CallTargets { .. }
            | FactValue::FunctionBoundaries { .. }
            | FactValue::NoReturn { .. } => true,
        }
    }
}

#[cfg(test)]
mod tests;
