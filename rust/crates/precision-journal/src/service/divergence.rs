//! The pending entry that another program's change holds up, and the choice that lets a user leave it.

use std::path::PathBuf;

use precision_attribution::{AttributionRecord, DecisionOrigin};
use precision_binary_model::InputIdentity;
use precision_project_format::{HeldFileWait, ProjectFile, ProjectManifest, read_recovered_file};
use precision_store::Store;

use super::journal::Journal;
use crate::digest::ContentDigest;
use crate::entry::JournalEntry;
use crate::error::JournalError;
use crate::recovery::{DivergedFile, DivergenceChoice, PendingDivergence};
use crate::revision::RevisionName;

impl<S: Store> Journal<S> {
    /// The recorded entry that cannot be written until a user chooses, with both versions of each changed file.
    ///
    /// `current_base` is the revision the project is on.
    /// Inspection never moves or deletes a file, including backups from a stopped change.
    /// `None` when no entry is pending, or when the pending one only waits to be written.
    ///
    /// # Errors
    ///
    /// The errors of the store and of reading the files.
    pub fn pending_divergence(
        &self,
        current_base: Option<&RevisionName>,
    ) -> Result<Option<PendingDivergence>, JournalError> {
        let _turn = Self::lock(&self.sequencer);
        let Some(entry) = self.first_pending()? else {
            return Ok(None);
        };
        self.divergence_of(&entry, current_base, &mut HeldFileWait::default())
    }

    /// Applies a human decision to the versions identified by `reviewed`.
    ///
    /// Returns where the versions that left their names are kept.
    /// Under [`DivergenceChoice::KeepTree`] the tree then holds changes the journal has not: import them next.
    ///
    /// # Errors
    ///
    /// [`JournalError::DivergenceChoiceRequiresHuman`] for a decision no person made.
    /// [`JournalError::NoDivergence`] when no pending entry waits for a choice.
    /// [`JournalError::DivergenceChanged`] when the versions or the pending entry have changed.
    /// [`JournalError::ChoiceStopped`] when a later file fails after versions were set aside.
    /// The errors of the store and of writing the files.
    pub fn resolve_divergence(
        &self,
        reviewed: InputIdentity,
        choice: DivergenceChoice,
        current_base: Option<&RevisionName>,
        who: &AttributionRecord,
    ) -> Result<Vec<PathBuf>, JournalError> {
        if who.decision_origin() != DecisionOrigin::Human {
            tracing::warn!(
                client = %who.client(),
                decision_origin = ?who.decision_origin(),
                "a choice between two versions is refused: a person makes it"
            );
            return Err(JournalError::DivergenceChoiceRequiresHuman);
        }
        let _turn = Self::lock(&self.sequencer);
        let mut wait = HeldFileWait::default();
        let entry = self.first_pending()?.ok_or(JournalError::NoDivergence)?;
        let divergence = self
            .divergence_of(&entry, current_base, &mut wait)?
            .ok_or(JournalError::NoDivergence)?;
        if divergence.identity() != reviewed {
            return Err(JournalError::DivergenceChanged);
        }
        // Never retire the only entry that can restore a missing or unreadable project manifest.
        if choice == DivergenceChoice::KeepTree
            && let Some(file) = divergence
                .files()
                .iter()
                .find(|file| file.file() == ProjectFile::Manifest)
        {
            let bytes = file.tree().ok_or(JournalError::MissingReviewedManifest)?;
            ProjectManifest::parse(bytes, &self.bounds)?;
        }
        // Only a human decision can resume unfinished file moves. Compare the versions again
        // afterwards, since restoring a displaced file can invalidate the reviewed state.
        let images = self.post_images(&entry)?;
        let sequence = divergence.sequence();
        for image in &images {
            let after = ContentDigest::of(image.bytes.as_deref().unwrap_or_default());
            self.settle_file(sequence, image.file, [image.before, after], &mut wait)?;
        }
        for file in divergence.files() {
            if self.held_file_bytes(file.file(), &mut wait)?.as_deref() != file.tree() {
                return Err(JournalError::DivergenceChanged);
            }
        }
        let mut kept = Vec::new();
        // Both walks use post-image order. A moved branch makes every file a reviewed file.
        let mut reviewed_files = divergence.files().iter().peekable();
        let written = images.into_iter().try_for_each(|image| {
            let inspected = reviewed_files.next_if(|file| file.file() == image.file);
            if choice == DivergenceChoice::KeepTree && inspected.is_some() {
                return Ok(());
            }
            kept.extend(self.write_image(sequence, &image, inspected, &mut wait)?);
            Ok(())
        });
        if let Err(source) = written.and_then(|()| self.mark_materialized(sequence)) {
            // The paths are the only way the user learns where the versions that left their names are.
            return Err(if kept.is_empty() {
                source
            } else {
                JournalError::ChoiceStopped {
                    kept,
                    source: Box::new(source).into(),
                }
            });
        }
        self.announce(&entry);
        tracing::info!(entry = %sequence, ?choice, ?kept, "a user chose between two versions");
        Ok(kept)
    }

    /// Why `entry` waits for a choice, `None` when it only waits to be written.
    fn divergence_of(
        &self,
        entry: &JournalEntry,
        current_base: Option<&RevisionName>,
        wait: &mut HeldFileWait,
    ) -> Result<Option<PendingDivergence>, JournalError> {
        let sequence = entry.sequence();
        let digest = |bytes: Option<&[u8]>| ContentDigest::of(bytes.unwrap_or_default());
        let mut files = Vec::new();
        for image in self.post_images(entry)? {
            let after = digest(image.bytes.as_deref());
            let path = self.path_of(image.file)?;
            let tree = read_recovered_file(
                &path,
                &self.bounds,
                wait,
                |found| [image.before, after].contains(&digest(found)),
                |found| digest(found) == after,
            )
            .map_err(|failure| Self::change_failure(sequence, &path, failure))?;
            let found = digest(tree.as_deref());
            if entry.base() != current_base || (found != image.before && found != after) {
                files.push(DivergedFile {
                    file: image.file,
                    tree,
                    recorded: image.bytes,
                });
            }
        }
        let recorded_base = entry.base().cloned();
        let current_base = current_base.cloned();
        if files.is_empty() && recorded_base == current_base {
            return Ok(None);
        }
        Ok(Some(PendingDivergence {
            sequence,
            recorded_base,
            current_base,
            files,
        }))
    }
}
