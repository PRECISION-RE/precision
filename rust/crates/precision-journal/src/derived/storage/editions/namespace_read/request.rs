use std::ops::ControlFlow;

use precision_claims::NamespaceId;
use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};
use precision_store::StoreRead;

use super::assessment::{NamespaceAssessment, NamespaceCensus, ScopedOutcome};
use crate::derived::FamilyTables;
use crate::derived::isolation_buffer::grow_projection_checked;
use crate::derived::storage::editions::identity::EditionIdentity;
use crate::derived::storage::editions::item_inventory::{InventoryState, can_replay_inventory};
use crate::derived::storage::editions::item_partition::{
    RecordedInventory, verify_recorded_item_source,
};
use crate::derived::storage::editions::location::{EDITION_KEY_BYTES, EditionLocation};
use crate::derived::storage::editions::metadata::HeaderSources;
use crate::derived::storage::editions::resolve::{ProductionEnvelope, read_projected_production};
use crate::derived::storage::namespace_measures::{
    NamespaceMeasures, NamespaceMetadataMeasures, ProductionDigest,
};
use crate::derived::storage::{AccountedRows, NamespaceUnverified, UnverifiedOperation};
use crate::{DerivedError, JournalError, NamespaceSource, OpeningCheckpoint};

/// Logical namespace and original census policy, with no owned historical metadata.
#[derive(bon::Builder)]
pub(in crate::derived::storage) struct NamespaceRead<
    'namespace,
    'tables,
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
> {
    namespace: &'namespace NamespaceId,
    tables: &'tables FamilyTables,
    memory: &'memory ScopedMemory<'resources, A>,
}

enum Inspection<'call, 'scope, 'namespace, 'memory, 'resources, A: ResourceAdmission + ?Sized> {
    Complete {
        rows: Option<&'call mut AccountedRows>,
        assessment: &'call mut NamespaceAssessment<'scope, 'namespace, 'memory, 'resources, A>,
    },
    HeaderOnly(&'call mut HeaderSources<'scope, 'memory, 'resources, A>),
}

impl<A> Inspection<'_, '_, '_, '_, '_, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    fn retain(&mut self, outcome: NamespaceUnverified) -> Result<ControlFlow<()>, JournalError> {
        match self {
            Self::Complete { assessment, .. } => assessment.add(outcome),
            Self::HeaderOnly(sources) => sources.hold(),
        }
    }
}

impl<'namespace, 'memory, 'resources, A> NamespaceRead<'namespace, '_, 'memory, 'resources, A>
where
    A: ResourceAdmission<Error: Into<crate::DerivedError>> + ?Sized,
{
    /// Validates both actual roles and collects only scoped resource outcomes.
    pub(in crate::derived::storage) fn assess(
        self,
        reader: &(impl StoreRead + ?Sized),
    ) -> Result<
        ControlFlow<(), NamespaceAssessment<'memory, 'namespace, 'memory, 'resources, A>>,
        JournalError,
    > {
        self.assess_with_checkpoint(reader, &|| Ok(()))
    }

    /// Rechecks the metadata of a page that already completed its revision census on this snapshot.
    pub(in crate::derived::storage) fn read_header(
        self,
        reader: &(impl StoreRead + ?Sized),
        residency: &mut MemoryReservation<'memory, 'resources, A>,
    ) -> Result<
        ControlFlow<(), Option<crate::derived::storage::editions::metadata::AttestedHeader>>,
        JournalError,
    > {
        debug_assert!(reader.has_stable_read_view());
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let ControlFlow::Continue(mut sources) = HeaderSources::new(residency)? else {
            return Ok(ControlFlow::Break(()));
        };
        let (namespace, tables) = (self.namespace, self.tables);
        if self
            .inspect::<NamespaceMetadataMeasures>(
                reader,
                &OpeningCheckpoint::infallible(),
                Inspection::HeaderOnly(&mut sources),
            )?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let header = if sources.is_held() {
            None
        } else {
            let ControlFlow::Continue(header) = sources.materialize(reader, tables, namespace)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            Some(header)
        };
        drop(sources);
        Ok(crate::derived::projection_entry()?.map_continue(|()| header))
    }

    /// Checks each role and its complete item walk with the original shared caller checkpoint.
    pub(in crate::derived::storage) fn assess_with_checkpoint(
        self,
        reader: &(impl StoreRead + ?Sized),
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
    ) -> Result<
        ControlFlow<(), NamespaceAssessment<'memory, 'namespace, 'memory, 'resources, A>>,
        JournalError,
    > {
        if crate::derived::checked_checkpoint(&mut || checkpoint())?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let assessment = NamespaceAssessment::new(self.memory, self.namespace)?;
        self.inspect_complete(
            reader,
            &OpeningCheckpoint::journal(checkpoint),
            None,
            assessment,
        )
    }

    /// Assesses both roles by borrowing the caller's live census reservation.
    ///
    /// # Errors
    /// Original checkpoint, source, row or admission refusal.
    pub(in crate::derived::storage) fn assess_in<'scope>(
        self,
        reader: &(impl StoreRead + ?Sized),
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
        residency: &'scope mut MemoryReservation<'memory, 'resources, A>,
    ) -> Result<
        ControlFlow<(), NamespaceAssessment<'scope, 'namespace, 'memory, 'resources, A>>,
        JournalError,
    > {
        if crate::derived::checked_checkpoint(&mut || checkpoint())?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let ControlFlow::Continue(assessment) =
            NamespaceAssessment::new_in(self.namespace, residency)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        self.inspect_complete(
            reader,
            &OpeningCheckpoint::journal(checkpoint),
            None,
            assessment,
        )
    }

    /// Counts rows in the active family's existing storage and returns the
    /// namespace's outcomes only after completing its original verification.
    pub(in crate::derived::storage) fn census_with_checkpoint<'scope>(
        self,
        reader: &(impl StoreRead + ?Sized),
        checkpoint: &OpeningCheckpoint<'_>,
        rows: &mut AccountedRows,
        residency: &'scope mut MemoryReservation<'memory, 'resources, A>,
    ) -> Result<
        ControlFlow<(), NamespaceAssessment<'scope, 'namespace, 'memory, 'resources, A>>,
        JournalError,
    > {
        if crate::derived::checked_checkpoint(&mut || checkpoint.check())?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let ControlFlow::Continue(assessment) =
            NamespaceAssessment::new_in(self.namespace, residency)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        self.inspect_complete(reader, checkpoint, Some(rows), assessment)
    }

    fn inspect_complete<'scope>(
        self,
        reader: &(impl StoreRead + ?Sized),
        checkpoint: &OpeningCheckpoint<'_>,
        rows: Option<&mut AccountedRows>,
        mut assessment: NamespaceAssessment<'scope, 'namespace, 'memory, 'resources, A>,
    ) -> Result<
        ControlFlow<(), NamespaceAssessment<'scope, 'namespace, 'memory, 'resources, A>>,
        JournalError,
    > {
        let inspection = Inspection::Complete {
            rows,
            assessment: &mut assessment,
        };
        let projected = if can_replay_inventory(reader, self.memory) {
            self.inspect::<NamespaceMetadataMeasures>(reader, checkpoint, inspection)?
        } else {
            self.inspect::<NamespaceMeasures>(reader, checkpoint, inspection)?
        };
        Ok(projected.map_continue(|()| assessment))
    }

    fn inspect<'scope, M: ProductionDigest>(
        &self,
        reader: &(impl StoreRead + ?Sized),
        opening: &OpeningCheckpoint<'_>,
        mut inspection: Inspection<'_, 'scope, 'namespace, 'memory, 'resources, A>,
    ) -> Result<ControlFlow<()>, JournalError> {
        let Self {
            namespace,
            tables,
            memory,
        } = *self;
        let complete = matches!(&inspection, Inspection::Complete { .. });
        let tags = size_of::<[Option<EditionIdentity>; 2]>() - 2 * size_of::<EditionIdentity>();
        let keys = complete.then(|| memory.reserve(tags as u64));
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let mut keys = keys
            .transpose()
            .map_err(Into::<DerivedError>::into)?
            .map(|frame| ([None, None], frame));
        if self
            .inspect_roles::<M>(reader, opening, &mut inspection, &mut keys)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        if let Inspection::Complete { rows, assessment } = inspection {
            let verified = keys.ok_or(DerivedError::UnreportedSourceInspection)?;
            // The opening caller owns the raw counters. Verification-only
            // readers keep the same walk and publish only its scoped outcomes.
            let row_frame =
                memory.reserve(size_of::<NamespaceCensus<'_, '_, '_, '_, '_, A>>() as u64);
            if crate::derived::projection_entry()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            let row_frame = row_frame.map_err(Into::<DerivedError>::into)?;
            let census = NamespaceCensus {
                rows,
                outcomes: assessment,
            };
            if super::rows::assess_rows(
                reader,
                tables,
                namespace,
                memory,
                verified,
                (census, row_frame),
                opening,
            )?
            .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
        }
        crate::derived::checked_checkpoint(&mut || opening.check())
    }

    fn inspect_roles<M: ProductionDigest>(
        &self,
        reader: &(impl StoreRead + ?Sized),
        opening: &OpeningCheckpoint<'_>,
        inspection: &mut Inspection<'_, '_, 'namespace, 'memory, 'resources, A>,
        keys: &mut Option<super::rows::VerifiedEditions<'memory, 'resources, A>>,
    ) -> Result<ControlFlow<()>, JournalError> {
        let mut checkpoint = || opening.check();
        let Self {
            namespace,
            tables,
            memory,
        } = *self;
        let mut confirmed_needed = true;
        let mut keys_verified = false;
        let stable = reader.has_stable_read_view();
        for role in [NamespaceSource::Observed, NamespaceSource::Confirmed] {
            if role == NamespaceSource::Confirmed && !confirmed_needed {
                continue;
            }
            if crate::derived::checked_checkpoint(&mut checkpoint)?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            let confirmed_probe =
                (stable && role == NamespaceSource::Observed).then_some(&mut confirmed_needed);
            let source = match read_projected_production::<A, M>(
                reader,
                tables,
                namespace,
                role,
                memory,
                confirmed_probe,
            ) {
                Ok(ControlFlow::Continue(Some(source))) => source,
                Ok(ControlFlow::Continue(None)) => continue,
                Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
                Err(cause) => {
                    let refusal = scoped(*namespace, UnverifiedOperation::HeaderValidation, cause)?;
                    if inspection.retain(refusal)?.is_break() {
                        return Ok(ControlFlow::Break(()));
                    }
                    continue;
                }
            };
            if let Some((known, frame)) = &mut *keys {
                if grow_projection_checked(frame, size_of::<EditionIdentity>() as u64)?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                *verified_edition(known, role) = Some(*source.edition());
            }
            if role == NamespaceSource::Observed {
                confirmed_needed = source.needs_confirmed_metadata();
            }
            if !keys_verified {
                source.verify_namespace_keys(reader, tables)?;
                keys_verified = true;
            }
            let attested = match source.validate_attestation(reader, tables) {
                Ok(ControlFlow::Continue(())) => true,
                Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
                Err(cause) => {
                    let refusal = scoped(*namespace, UnverifiedOperation::AttestationRow, cause)?;
                    if inspection.retain(refusal)?.is_break() {
                        return Ok(ControlFlow::Break(()));
                    }
                    false
                }
            };
            if let Inspection::HeaderOnly(sources) = inspection {
                if attested && sources.accept(role, &source)?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                continue;
            }
            if crate::derived::checked_checkpoint(&mut checkpoint)?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            let ControlFlow::Continue(items) = verify_items(
                reader,
                tables,
                *namespace,
                source,
                inspection,
                memory,
                &checkpoint,
            )?
            else {
                return Ok(ControlFlow::Break(()));
            };
            if items == ItemInspection::InventoryUnprepared
                && let Some((verified, frame)) = &mut *keys
                && verified_edition(verified, role).take().is_some()
            {
                let released = frame.shrink(size_of::<EditionIdentity>() as u64);
                debug_assert!(released);
            }
        }
        Ok(ControlFlow::Continue(()))
    }
}

/// Whether the item inventory of a role could be prepared, whatever its rows then proved.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ItemInspection {
    Inspected,
    InventoryUnprepared,
}

/// Verifies the items of one validated production and retains the outcome of a row that was not verified.
fn verify_items<'memory, 'resources, A, M>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    namespace: NamespaceId,
    source: ProductionEnvelope<'_, 'memory, 'resources, A, M>,
    inspection: &mut Inspection<'_, '_, '_, 'memory, 'resources, A>,
    memory: &'memory ScopedMemory<'resources, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), ItemInspection>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    M: ProductionDigest,
{
    let checkpoint_refused = std::cell::Cell::new(false);
    let inventory_state = std::cell::Cell::new(InventoryState::Available);
    let fixed_inventory = source.measures.measures().inventory().is_some();
    let checkpoint_bytes = size_of_val(&checkpoint_refused)
        + if fixed_inventory {
            0
        } else {
            size_of_val(&inventory_state)
        };
    let checkpoint_frame = memory.reserve(checkpoint_bytes as u64);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _checkpoint_frame = checkpoint_frame.map_err(Into::<crate::DerivedError>::into)?;
    let outcome = (|| {
        let position =
            memory.reserve((EDITION_KEY_BYTES + size_of::<MemoryReservation<'_, '_, A>>()) as u64);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _position = position.map_err(Into::<crate::DerivedError>::into)?;
        let (key, measures) = {
            let source = source;
            // The checked control already supplies both identities.
            // Keep the physical prefix through replay and index inspection.
            (
                EditionLocation::key_for(&namespace, source.edition()),
                source.measures,
            )
        };
        let mut check = || {
            let result = checkpoint();
            if result.is_err() {
                checkpoint_refused.set(true);
            }
            result
        };
        verify_recorded_item_source(
            reader,
            tables,
            &key,
            RecordedInventory {
                measures,
                state: &inventory_state,
            },
            memory,
            |cause| {
                inspection.retain(scoped(
                    namespace,
                    UnverifiedOperation::HeaderValidation,
                    cause,
                )?)
            },
            &mut check,
        )
    })();
    if checkpoint_refused.get() || inventory_state.get() == InventoryState::RetentionRefused {
        return crate::derived::refused_inspection(outcome);
    }
    let (items, operation) = if inventory_state.get() == InventoryState::PreparationRefused {
        (
            ItemInspection::InventoryUnprepared,
            UnverifiedOperation::HeaderValidation,
        )
    } else {
        (
            ItemInspection::Inspected,
            UnverifiedOperation::RowValidation,
        )
    };
    let unverified = match outcome {
        Ok(ControlFlow::Continue(verified)) => verified.unverified,
        Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
        Err(cause) => Some(scoped(namespace, operation, cause)?),
    };
    if let Some(outcome) = unverified
        && inspection.retain(outcome)?.is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(items))
}

fn verified_edition(
    editions: &mut [Option<EditionIdentity>; 2],
    role: NamespaceSource,
) -> &mut Option<EditionIdentity> {
    let [observed, confirmed] = editions;
    match role {
        NamespaceSource::Observed => observed,
        NamespaceSource::Confirmed => confirmed,
    }
}

pub(in crate::derived::storage::editions) fn scoped(
    namespace: NamespaceId,
    operation: UnverifiedOperation,
    cause: JournalError,
) -> Result<NamespaceUnverified, JournalError> {
    scoped_fields(namespace.identity_ref().digest(), operation, cause)
        .map(|scope| scope.with_namespace(namespace))
}

pub(in crate::derived::storage::editions) fn scoped_fields(
    namespace_digest: &[u8; crate::derived::storage::keys::NAMESPACE_KEY_LEN],
    operation: UnverifiedOperation,
    cause: JournalError,
) -> Result<ScopedOutcome, JournalError> {
    match cause {
        JournalError::Derived(DerivedError::NamespaceUnverified { outcome })
            if outcome.namespace.identity_ref().digest() == namespace_digest =>
        {
            Ok(ScopedOutcome::from_outcome(outcome))
        }
        JournalError::Derived(refusal) => match NamespaceUnverified::pass_memory_figure(&refusal) {
            Some((limit, figure)) => Ok(ScopedOutcome::new(operation, limit, figure)),
            None => Err(JournalError::Derived(refusal)),
        },
        other => Err(other),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use precision_binary_model::InputIdentity;
    use precision_resource_bounds::{
        DiagnosticContinuation, DiagnosticReservations, ResourceBound, ResourceBoundError,
        ResourceBounds,
    };
    use precision_store::Store;
    use precision_store_redb::RedbStore;

    use super::*;

    #[derive(Default)]
    struct OneShotAdmission {
        bounds: ResourceBounds,
        armed: Cell<bool>,
        refused: Cell<Option<u64>>,
        source_checks_before_arming: Cell<usize>,
        resumed_source: Cell<bool>,
    }

    impl ResourceAdmission for OneShotAdmission {
        type Error = ResourceBoundError;
        type Registration = ();

        fn resource_refusal(&self, cause: ResourceBoundError) -> Self::Error {
            cause
        }

        fn check(&self, bound: ResourceBound, attempted: u64) -> Result<(), Self::Error> {
            self.bounds.check(bound, attempted)
        }

        fn checked_total(
            &self,
            bound: ResourceBound,
            current: u64,
            additional: u64,
        ) -> Result<u64, Self::Error> {
            self.bounds.checked_total(bound, current, additional)
        }

        fn admit_live_memory(
            &self,
            current: u64,
            additional: u64,
            registration: &mut (),
        ) -> Result<(), Self::Error> {
            if self.armed.replace(false) {
                self.refused.set(Some(additional));
                let attempted = current + additional;
                return Err(ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory,
                    limit: attempted - 1,
                    attempted,
                });
            }
            self.bounds
                .admit_live_memory(current, additional, registration)
        }

        fn admit_source_scratch(
            &self,
            current: u64,
            additional: u64,
            registration: &mut (),
        ) -> Result<(), Self::Error> {
            self.bounds
                .admit_source_scratch(current, additional, registration)
        }

        fn local_source_checkpoint(&self) -> Option<Result<(), Self::Error>> {
            if self.refused.get().is_some() {
                self.resumed_source.set(true);
            } else if let Some(remaining) = self.source_checks_before_arming.get().checked_sub(1) {
                self.source_checks_before_arming.set(remaining);
                if remaining == 0 {
                    self.armed.set(true);
                }
            }
            None
        }

        fn prepare_diagnostic_retention(
            &self,
            reservations: DiagnosticReservations<'_, '_>,
            resume: &mut DiagnosticContinuation<'_>,
        ) -> Result<(), Self::Error> {
            self.bounds
                .prepare_diagnostic_retention(reservations, resume)
        }
    }

    #[test]
    fn a_transient_role_admission_refusal_cannot_hide_the_missing_shared_control() {
        let directory = tempfile::tempdir().unwrap();
        let store = RedbStore::open(&directory.path().join("missing-control.redb")).unwrap();
        let reader = store.read().unwrap();
        assert!(reader.has_stable_read_view());
        let namespace = NamespaceId::new(InputIdentity::of_content(b"missing shared control"));
        let tables = FamilyTables::of(crate::FamilyGeneration::FIRST);
        let admission = OneShotAdmission::default();
        let memory = ScopedMemory::new(&admission);
        let checkpoints = Cell::new(0);
        let result = NamespaceRead::builder()
            .namespace(&namespace)
            .tables(&tables)
            .memory(&memory)
            .build()
            .assess_with_checkpoint(&reader, &|| {
                checkpoints.set(checkpoints.get() + 1);
                if checkpoints.get() == 2 {
                    admission.armed.set(true);
                }
                Ok(())
            });
        let observed_input = size_of::<(&NamespaceId, &mut bool)>() as u64;
        assert_eq!(admission.refused.get(), Some(observed_input));
        assert_eq!(checkpoints.get(), 3);
        assert!(
            matches!(result, Err(JournalError::Derived(DerivedError::RouteWithoutHeader {
            namespace: missing,
        })) if missing == namespace)
        );
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn a_scoped_production_refusal_does_not_replay_a_proved_current_alias() {
        let fixture = super::super::super::tests::resolved_fixture::fixture(0, true);
        let reader = fixture.store.read().unwrap();
        let admission = OneShotAdmission::default();
        // Current control checks around its literal digest before the production lookup.
        admission.source_checks_before_arming.set(2);
        let memory = ScopedMemory::new(&admission);
        let ControlFlow::Continue(assessed) = NamespaceRead::builder()
            .namespace(&fixture.observed.namespace)
            .tables(&fixture.tables)
            .memory(&memory)
            .build()
            .assess(&reader)
            .unwrap()
        else {
            panic!("namespace assessment stopped");
        };
        assert!(admission.refused.get().is_some());
        assert!(!admission.resumed_source.get());
        let mut seen = 0;
        let visited = assessed
            .visit(&mut |outcome| {
                assert_eq!(outcome.namespace, fixture.observed.namespace);
                assert_eq!(outcome.operation, UnverifiedOperation::HeaderValidation);
                seen += 1;
                Ok(ControlFlow::<std::convert::Infallible>::Continue(()))
            })
            .unwrap();
        assert!(matches!(
            visited,
            ControlFlow::Continue(ControlFlow::Continue(()))
        ));
        assert_eq!(seen, 1);
        drop(assessed);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
