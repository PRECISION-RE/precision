use super::opening_checkpoint::OpeningCheckpoint;
use super::prepared_family_isolation::PreparedFamilyIsolation;
use crate::derived::{
    CatalogInitialization, OpeningOutcomes, initialize_catalog, read_opening_outcomes,
};
use crate::{Journal, JournalError};
use precision_store::{Store, StoreWriter};
use std::ops::ControlFlow;

impl<S: Store> Journal<S> {
    /// Keeps the namespaces the pass memory could not verify, and says so.
    fn record_unverified(&self, unverified: OpeningOutcomes) {
        if !unverified.is_empty() {
            tracing::warn!(
                unverified = ?unverified,
                "namespaces that the pass memory cannot verify are held out of the view"
            );
        }
        *Self::lock(&self.unverified) = Some(unverified);
    }

    /// Bootstrap after the durable prefix reaches the tree; existing roots remain read-only.
    ///
    /// A catalogue whose families or namespaces are damaged is isolated first, see
    /// [`Journal::isolate_damage`]; the catalogue it leaves is read again before the bootstrap goes on.
    pub(super) fn prepare_derived_catalog<'workspace, A>(
        &self,
        memory: &'workspace precision_resource_bounds::ScopedMemory<'_, A>,
        opening: &OpeningCheckpoint<'_>,
        isolation: &mut Option<PreparedFamilyIsolation<'workspace>>,
    ) -> Result<ControlFlow<(), CatalogInitialization>, JournalError>
    where
        A: precision_resource_bounds::ResourceAdmission<Error: Into<crate::DerivedError>> + ?Sized,
    {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let checkpoint_refused = std::cell::Cell::new(false);
        let checked_checkpoint = opening.report_to(&checkpoint_refused);
        let mut invalid_root = None;
        let verified = read_opening_outcomes(
            &self.store.read()?,
            memory,
            &checked_checkpoint,
            &mut invalid_root,
        );
        if checkpoint_refused.get() {
            return crate::derived::refused_inspection(verified);
        }
        match verified {
            Ok(ControlFlow::Continue(Some(unverified))) => {
                self.record_unverified(unverified);
                return Ok(ControlFlow::Continue(CatalogInitialization::Existing));
            }
            Ok(ControlFlow::Continue(None)) => {}
            Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
            Err(cause) => {
                let ControlFlow::Continue(prepared) =
                    self.isolate_damage(cause, invalid_root, memory, opening)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                // The acceptance and its retained outcomes belong to the fresh post-commit snapshot.
                let ControlFlow::Continue(outcomes) =
                    read_opening_outcomes(&self.store.read()?, memory, opening, &mut None)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                if let Some(unverified) = outcomes {
                    self.record_unverified(unverified);
                }
                *isolation = Some(prepared);
                return Ok(ControlFlow::Continue(CatalogInitialization::Isolated));
            }
        }
        let mut writer = match self.writer_for_mutation() {
            Ok(writer) => writer,
            Err(JournalError::NotMaterialized { sequence }) => {
                return Ok(ControlFlow::Continue(CatalogInitialization::Pending {
                    sequence,
                }));
            }
            Err(cause) => return Err(cause),
        };
        let ControlFlow::Continue(initialization) =
            initialize_catalog(&mut writer, memory, opening)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if initialization == CatalogInitialization::Initialized {
            writer
                .commit()
                .map_err(|source| JournalError::CommitUncertain {
                    sequence: None,
                    source,
                })?;
        }
        Ok(ControlFlow::Continue(initialization))
    }
}
