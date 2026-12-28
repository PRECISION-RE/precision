use precision_claims::{Claim, ClaimId, Element};
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{ResourceAdmission, RunAttestation};
use precision_store::StoreWriter;
use precision_wire_model::WireValue;
use std::ops::ControlFlow;

use super::super::index_key_bytes::ReservedIndexKey;
use super::super::item_key::EditionItemKeyBytes;
use super::super::location::{EDITION_KEY_BYTES, EditionLocation};
use super::ImmutableStageError;
use super::record::stage_record;
use super::record_id::ImmutableRecordId;
use super::row::ImmutableRow;
use super::value::ImmutableValue;
use crate::derived::FamilyTables;
use crate::derived::accounting::RowDiff;
use crate::derived::storage::RowKind;
use crate::{DerivedError, JournalError};

/// One source's borrowed row writes under a single caller checkpoint and account.
pub(in crate::derived::storage::editions) struct RowStager<
    'call,
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
    W,
> {
    writer: &'call mut W,
    tables: &'call FamilyTables,
    location: EditionLocation,
    memory: &'memory ScopedMemory<'resources, A>,
    checkpoint: &'call mut dyn FnMut() -> Result<(), JournalError>,
}

impl<'call, 'memory, 'resources, A, W> RowStager<'call, 'memory, 'resources, A, W>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    W: StoreWriter,
{
    /// Borrows the actual writer, source and original checkpoint for one staging pass.
    pub(in crate::derived::storage::editions) fn new(
        writer: &'call mut W,
        tables: &'call FamilyTables,
        location: EditionLocation,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &'call mut dyn FnMut() -> Result<(), JournalError>,
    ) -> Self {
        Self {
            writer,
            tables,
            location,
            memory,
            checkpoint,
        }
    }

    fn record(
        &mut self,
        key: &[u8],
        record: ImmutableRecordId,
        value: ImmutableValue<'_>,
    ) -> Result<ControlFlow<(), RowDiff>, ImmutableStageError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let frame = self.memory.reserve(
            (size_of::<ImmutableRow<'_>>()
                + size_of::<ControlFlow<(), RowDiff>>()
                + size_of::<Option<u64>>()) as u64,
        );
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _frame = frame
            .map_err(Into::<DerivedError>::into)
            .map_err(JournalError::from)?;
        let checkpoint = &mut self.checkpoint;
        let ControlFlow::Continue(written) = stage_record(
            self.writer,
            self.tables,
            &ImmutableRow {
                location: self.location,
                record,
                key,
                value,
            },
            self.memory,
            &mut || checkpoint(),
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        Ok(ControlFlow::Continue(written.row_diff(key.len())?))
    }

    /// Stages a canonical claim with its exact empty owner and element index rows.
    ///
    /// # Errors
    /// Original admission, key, immutable conflict, checkpoint or store refusal.
    pub(in crate::derived::storage::editions) fn claim(
        &mut self,
        claim: &Claim,
    ) -> Result<ControlFlow<(), RowDiff>, ImmutableStageError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let key_frame = self.memory.reserve(
            (size_of::<EditionItemKeyBytes>()
                + size_of::<ClaimId>()
                + size_of::<Element>()
                + size_of::<ControlFlow<(), RowDiff>>()) as u64,
        );
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _key_frame = key_frame
            .map_err(Into::<DerivedError>::into)
            .map_err(JournalError::from)?;
        let identity = claim.id();
        let key = EditionItemKeyBytes::new(self.location, RowKind::Claim, identity.digest())?;
        let ControlFlow::Continue(mut written) = self.record(
            key.as_slice(),
            ImmutableRecordId::Claim(identity),
            ImmutableValue::Record(claim),
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let owner = ReservedIndexKey::owner(self.location, identity, self.memory);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let owner = owner.map_err(JournalError::from)?;
        let ControlFlow::Continue(owner_write) = self.record(
            owner.as_slice(),
            ImmutableRecordId::Owner(identity),
            ImmutableValue::Empty,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        written = written.combined(owner_write).map_err(JournalError::from)?;
        drop(owner);
        let element = claim.content().element();
        let index = ReservedIndexKey::element(self.location, identity, &element, self.memory);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let index = index.map_err(JournalError::from)?;
        let ControlFlow::Continue(element_write) = self.record(
            index.as_slice(),
            ImmutableRecordId::Element {
                claim: identity,
                element,
            },
            ImmutableValue::Empty,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        written = written
            .combined(element_write)
            .map_err(JournalError::from)?;
        Ok(ControlFlow::Continue(written))
    }

    /// Stages one declared ordinal kind in its actual input order.
    ///
    /// # Errors
    /// Original admission, ordinal/key, immutable conflict, checkpoint or store refusal.
    pub(in crate::derived::storage::editions) fn ordinals<V: WireValue>(
        &mut self,
        kind: RowKind,
        values: &[V],
    ) -> Result<ControlFlow<(), RowDiff>, ImmutableStageError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let frame = self.memory.reserve(
            (size_of::<EditionItemKeyBytes>()
                + size_of::<ControlFlow<(), RowDiff>>()
                + size_of::<u64>()) as u64,
        );
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _frame = frame
            .map_err(Into::<DerivedError>::into)
            .map_err(JournalError::from)?;
        let mut written = RowDiff::default();
        for (index, value) in values.iter().enumerate() {
            let ordinal = u64::try_from(index)
                .map_err(|source| ImmutableStageError::Ordinal { index, source })?;
            let key = EditionItemKeyBytes::new(self.location, kind, &ordinal.to_be_bytes())?;
            let ControlFlow::Continue(row) = self.record(
                key.as_slice(),
                ImmutableRecordId::Ordinal { kind, ordinal },
                ImmutableValue::Record(value),
            )?
            else {
                return Ok(ControlFlow::Break(()));
            };
            written = written.combined(row).map_err(JournalError::from)?;
        }
        Ok(ControlFlow::Continue(written))
    }

    /// Stages the actual consumed-resource identity encoding.
    ///
    /// # Errors
    /// Original admission, immutable conflict, checkpoint or store refusal.
    pub(in crate::derived::storage::editions) fn attestation(
        &mut self,
        value: &RunAttestation,
    ) -> Result<ControlFlow<(), RowDiff>, ImmutableStageError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let key_frame = self.memory.reserve(EDITION_KEY_BYTES as u64);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _key_frame = key_frame
            .map_err(Into::<DerivedError>::into)
            .map_err(JournalError::from)?;
        let key = self.location.key();
        self.record(
            &key,
            ImmutableRecordId::Attestation,
            ImmutableValue::Identity(value),
        )
    }
}
