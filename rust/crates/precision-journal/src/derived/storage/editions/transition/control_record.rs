use std::ops::ControlFlow;

use precision_claims::NamespaceId;
use precision_project_format::{CompareSink, CountSink, EmissionError, EmissionMode};
use precision_resource_bounds::ResourceAdmission;
use precision_resource_bounds::{MemoryReservation, ScopedMemory};
use precision_store::{ReserveError, StoreWriter};

use super::TransitionError;
use crate::derived::FamilyTables;
use crate::derived::accounting::{RowDiff, add};
use crate::derived::storage::editions::control::NamespaceControl;
use crate::derived::storage::emission::{CanonicalEmissionError, EMISSION_FRAME_BYTES, emit};
use crate::derived::storage::reserved_fill_sink::ReservedFillSink;
use crate::{DerivedError, JournalError, NamespaceState};

/// Borrowed lifecycle record with its exact proposed physical replacement figures.
#[derive(bon::Builder)]
#[builder(start_fn(vis = ""), builder_type(vis = ""))]
pub(super) struct PreparedControl<'state, 'memory, 'resources, A: ResourceAdmission + ?Sized> {
    pub(super) value: NamespaceControl<&'state NamespaceState>,
    pub(super) namespace: NamespaceId,
    length: usize,
    writes: RowDiff,
    memory: &'memory ScopedMemory<'resources, A>,
    _reservation: MemoryReservation<'memory, 'resources, A>,
}

impl<'state, 'memory, 'resources, A> PreparedControl<'state, 'memory, 'resources, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    /// Compares the proposal against this writer, including earlier changes in its transaction.
    pub(super) fn prepare(
        writer: &impl StoreWriter,
        tables: &FamilyTables,
        namespace: NamespaceId,
        value: NamespaceControl<&'state NamespaceState>,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), Self>, TransitionError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let reservation = memory.reserve(size_of::<Self>() as u64);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let reservation = reservation
            .map_err(Into::<DerivedError>::into)
            .map_err(JournalError::from)?;
        let frame = memory.reserve(
            (EMISSION_FRAME_BYTES
                + size_of::<CountSink>()
                + size_of::<CompareSink<'_>>()
                + size_of::<Option<Result<ControlFlow<(), (bool, u64)>, CanonicalEmissionError>>>())
                as u64,
        );
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _frame = frame
            .map_err(Into::<DerivedError>::into)
            .map_err(JournalError::from)?;
        let mut count = CountSink::default();
        if emit(&value, EmissionMode::Record, &mut count, checkpoint)
            .map_err(CanonicalEmissionError::into_journal)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let counted = count.count();
        let length = usize::try_from(counted)
            .map_err(|_| TransitionError::ControlLength { length: counted })?;
        let identity = namespace.identity();
        let key = identity.digest();
        let mut compared = None;
        let visited = writer.visit(
            tables.namespaces().map_err(JournalError::from)?,
            key,
            &mut |_, stored| {
                let mut sink = CompareSink::new(stored);
                let comparison = match emit(&value, EmissionMode::Record, &mut sink, checkpoint)
                    .and_then(|flow| match flow {
                        ControlFlow::Continue(()) => sink
                            .finish()
                            .map(ControlFlow::Continue)
                            .map_err(CanonicalEmissionError::Emission),
                        ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
                    }) {
                    Ok(ControlFlow::Continue(())) => {
                        Ok(ControlFlow::Continue((true, stored.len() as u64)))
                    }
                    Ok(ControlFlow::Break(())) => Ok(ControlFlow::Break(())),
                    Err(CanonicalEmissionError::Emission(EmissionError::Mismatch)) => {
                        Ok(ControlFlow::Continue((false, stored.len() as u64)))
                    }
                    Err(cause) => Err(cause),
                };
                let stopped = !matches!(&comparison, Ok(ControlFlow::Continue(_)));
                compared = Some(comparison);
                if stopped {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            },
        );
        let previous = compared
            .transpose()
            .map_err(CanonicalEmissionError::into_journal)?;
        let previous = match previous {
            Some(ControlFlow::Continue(previous)) => Some(previous),
            Some(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
            None => None,
        };
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        visited.map_err(JournalError::from)?;
        let difference = Self::control_changes(previous, key.len() as u64, counted)?;
        Ok(ControlFlow::Continue(
            Self::builder()
                .value(value)
                .namespace(namespace)
                .length(length)
                .writes(difference)
                .memory(memory)
                .reservation(reservation)
                .build(),
        ))
    }

    fn control_changes(
        previous: Option<(bool, u64)>,
        key_bytes: u64,
        counted: u64,
    ) -> Result<RowDiff, JournalError> {
        Ok(match previous {
            Some((true, _)) => RowDiff::default(),
            previous => RowDiff {
                written: 1,
                deleted: 0,
                added: add(key_bytes, counted)?,
                removed: previous
                    .map(|(_, bytes)| add(key_bytes, bytes))
                    .transpose()?
                    .unwrap_or(0),
            },
        })
    }

    /// Proposed raw control-row change, valid before staging begins.
    pub(super) fn writes(&self) -> RowDiff {
        self.writes
    }

    /// Replaces the logical role record under its original backend staging admission.
    pub(super) fn stage(
        &self,
        writer: &mut impl StoreWriter,
        tables: &FamilyTables,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), RowDiff>, TransitionError> {
        if crate::derived::checked_checkpoint(checkpoint)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if self.writes.written == 0 {
            return Ok(ControlFlow::Continue(self.writes));
        }
        let frame = self.memory.reserve(
            (EMISSION_FRAME_BYTES
                + size_of::<ReservedFillSink<'_, '_>>()
                + size_of::<Result<ControlFlow<()>, ReserveError<JournalError>>>())
                as u64,
        );
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _frame = frame
            .map_err(Into::<DerivedError>::into)
            .map_err(JournalError::from)?;
        let staging = self.memory.reserve(self.length as u64);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _staging = staging
            .map_err(Into::<DerivedError>::into)
            .map_err(JournalError::from)?;
        let staged = writer
            .reserve(
                tables.namespaces().map_err(JournalError::from)?,
                self.namespace.identity().digest(),
                self.length,
                |fill| {
                    emit(
                        &self.value,
                        EmissionMode::Record,
                        &mut ReservedFillSink::new(fill),
                        checkpoint,
                    )
                    .map_err(CanonicalEmissionError::into_journal)
                },
            )
            .map_err(|cause| match cause {
                ReserveError::Emitter(cause) => cause,
                ReserveError::Fill(cause) => JournalError::Reservation(ReserveError::Fill(cause)),
                ReserveError::Store(cause) => JournalError::Store(cause),
            })?;
        if staged.is_break() || crate::derived::checked_checkpoint(checkpoint)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(self.writes))
    }
}
