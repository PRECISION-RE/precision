use precision_store::{Store, StoreWriter};
use std::ops::ControlFlow;

use crate::derived::advance_generation;
use crate::{AnalysisRevision, FamilyGeneration, GenerationAdvance, Journal, JournalError};

impl<S: Store> Journal<S> {
    /// Opens the next family generation, selects it, and seals the families named by `seal`.
    ///
    /// `expected` is the revision the caller read before it decided to advance. The advance is refused with
    /// [`JournalError::FamilyGenerationViewChanged`], before anything is staged, when the store is at another revision, so
    /// a retry of an advance whose commit was uncertain is refused when that commit landed: after a
    /// [`JournalError::CommitUncertain`], reopen, read the revision of the recovered store, and decide again.
    ///
    /// Each sealed family is preserved exactly as it is, named by no route and read by no reader. The routes that
    /// reached it are withdrawn, so the namespaces they named leave the active catalogue. When the selected family is
    /// sealed the catalogue takes a fresh incarnation and every write made under the old one is refused. One
    /// transaction makes the descriptors, the routes, the selector and the successor root visible together.
    /// A nested source stop returns `ControlFlow::Break` before mutation.
    ///
    /// # Errors
    ///
    /// [`JournalError::FamilyGenerationViewChanged`] when the store is not at `expected`, whatever `seal` names;
    /// [`crate::DerivedError::UnknownFamily`] and [`crate::DerivedError::FamilyAlreadySealed`] for a generation that
    /// cannot be sealed, the accounting and revision refusals of the successor root, and the store errors; a refusal
    /// leaves the store unchanged.
    pub fn advance_family_generation(
        &self,
        expected: AnalysisRevision,
        seal: &[FamilyGeneration],
    ) -> Result<ControlFlow<(), GenerationAdvance>, JournalError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _turn = Self::lock(&self.sequencer);
        let mut writer = self.writer_for_mutation()?;
        let reader = self.read_before_mutation(&writer)?;
        let ControlFlow::Continue(actual) =
            super::snapshot_read::current_revision(&reader, &self.bounds, &self.format_version)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        drop(reader);
        if expected != actual {
            return Err(JournalError::FamilyGenerationViewChanged(
                Box::new(
                    crate::AnalysisRevisionConflict::builder()
                        .expected(expected)
                        .actual(actual)
                        .build(),
                )
                .into(),
            ));
        }
        let ControlFlow::Continue(advance) = advance_generation(&mut writer, seal, self.bounds())?
        else {
            return Ok(ControlFlow::Break(()));
        };
        writer
            .commit()
            .map_err(|source| JournalError::CommitUncertain {
                sequence: None,
                source,
            })?;
        tracing::info!(
            sealed = advance.sealed.len(),
            opened = advance.opened.get(),
            withdrawn_namespaces = advance.withdrawn.len(),
            "family generation advanced"
        );
        Ok(ControlFlow::Continue(advance))
    }
}
