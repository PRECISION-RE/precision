use precision_binary_model::{InputIdentity, InputIdentityHasher};
use precision_project_format::{
    CanonicalStoredRoot, EmissionMode, HashSink, emit_scoped, emit_scoped_checked,
};
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{MemoryReservation, ResourceAdmission};
use precision_wire_model::{
    ProjectionError, SourceModel, WireValue, projection_checkpoint, projection_checkpoint_after,
};

use std::ops::ControlFlow;

use super::checked_emission_failure;
use crate::{DerivedError, JournalError};

const IDENTITY_HASH_BYTES: u64 = size_of::<HashSink>() as u64;
pub(in crate::derived) const STORED_HASH_CHECKPOINT_BYTES: usize = 4 * 1024;

/// Hashes the proved canonical bytes after the typed projection has been released.
pub(in crate::derived::storage) fn hash_canonical_row<Root: SourceModel, A>(
    row: &CanonicalStoredRoot<'_, '_, '_, A, Root>,
) -> Result<ControlFlow<(), InputIdentity>, DerivedError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    hash_stored_bytes(row.identity_bytes(), row.memory(), stored_hash_checkpoint)
}

/// Hashes exact stored bytes without reopening a typed projection.
pub(in crate::derived) fn hash_stored_bytes<A, E>(
    bytes: &[u8],
    memory: &ScopedMemory<'_, A>,
    mut checkpoint: impl FnMut(&ScopedMemory<'_, A>) -> Result<ControlFlow<()>, E>,
) -> Result<ControlFlow<(), InputIdentity>, E>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    E: From<DerivedError>,
{
    if checkpoint(memory)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let frame =
        stored_hash_workspace::<A, E>(size_of_val(&checkpoint)).map_err(DerivedError::from)?;
    let reservation = memory.reserve(frame);
    if projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let _reservation = reservation.map_err(Into::<DerivedError>::into)?;
    hash_admitted_bytes(bytes, || checkpoint(memory))
}

pub(in crate::derived) enum ReusedHashRefusal<Admission> {
    Projection(precision_wire_model::ProjectionError),
    Admission(Admission),
}

type ReusedHashReply<Admission> =
    Result<ControlFlow<(), InputIdentity>, ReusedHashRefusal<Admission>>;

impl<Admission: Into<DerivedError>> ReusedHashRefusal<Admission> {
    pub(in crate::derived) fn into_derived(self) -> DerivedError {
        match self {
            Self::Projection(source) => source.into(),
            Self::Admission(source) => source.into(),
        }
    }
}

pub(in crate::derived) struct AdmittedStoredHash<
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
    const PASSIVE: bool,
>(MemoryReservation<'memory, 'resources, A>);

impl<'memory, 'resources, A: ResourceAdmission + ?Sized, const PASSIVE: bool>
    AdmittedStoredHash<'memory, 'resources, A, PASSIVE>
{
    pub(in crate::derived) fn hash(self, bytes: &[u8]) -> (Self, ReusedHashReply<A::Error>) {
        let hashed = if !PASSIVE {
            self.hash_active(bytes)
        } else if has_passive_hash_workspace(&self.0) {
            hash_inert_stored_bytes(bytes).map_err(ReusedHashRefusal::Projection)
        } else {
            Err(ReusedHashRefusal::Projection(
                ProjectionError::UnreportedTypedFailure,
            ))
        };
        (self, hashed)
    }

    fn hash_active(&self, bytes: &[u8]) -> ReusedHashReply<A::Error> {
        let memory = self.0.workspace();
        hash_admitted_bytes(bytes, || {
            stored_hash_checkpoint_with(
                memory,
                ReusedHashRefusal::Projection,
                ReusedHashRefusal::Admission,
            )
        })
    }

    pub(in crate::derived) fn into_reservation(self) -> MemoryReservation<'memory, 'resources, A> {
        self.0
    }
}

pub(in crate::derived) const fn reused_hash_setup_bytes<A: ResourceAdmission + ?Sized>() -> usize {
    let grant = size_of::<MemoryReservation<'_, '_, A>>();
    let original = size_of::<Result<(), A::Error>>();
    let projection = size_of::<Result<ControlFlow<()>, precision_wire_model::ProjectionError>>();
    let retaining = grant + size_of::<&ScopedMemory<'_, A>>();
    let checking = retaining + size_of::<Option<Result<(), A::Error>>>();
    let growing = grant + size_of::<&mut MemoryReservation<'_, '_, A>>() + original;
    let refusing = original + projection;
    let returning = size_of::<
        Result<ControlFlow<(), AdmittedStoredHash<'_, '_, A, false>>, ReusedHashRefusal<A::Error>>,
    >();
    let setup = if checking > growing {
        checking
    } else {
        growing
    };
    let selection = if retaining + projection > refusing {
        retaining + projection
    } else {
        refusing
    };
    let setup = if setup > selection { setup } else { selection };
    if setup > returning { setup } else { returning }
}

/// Reuses a consumed source projection's unregistered grant on its original ledger.
pub(in crate::derived) fn prepare_reused_hash<'memory, 'resources, A, const PASSIVE: bool>(
    mut frame: MemoryReservation<'memory, 'resources, A>,
    persistent: usize,
) -> Result<
    ControlFlow<(), AdmittedStoredHash<'memory, 'resources, A, PASSIVE>>,
    ReusedHashRefusal<A::Error>,
>
where
    A: ResourceAdmission + ?Sized,
{
    debug_assert!(frame.has_unregistered_debit());
    if projection_checkpoint()
        .map_err(ReusedHashRefusal::Projection)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    if let Some(Err(source)) = frame.workspace().admission().local_source_checkpoint() {
        drop(frame);
        return reused_hash_refusal(source);
    }
    if projection_checkpoint()
        .map_err(ReusedHashRefusal::Projection)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let working = reused_hash_workspace::<A, PASSIVE>().map_err(ReusedHashRefusal::Projection)?;
    let required = precision_wire_model::checked_workspace_size(working, &[persistent])
        .map_err(ReusedHashRefusal::Projection)?;
    // The raw decision and the projection verdict occupy successive phases
    // on success. A terminal refusal releases the unregistered grant first.
    if let Err(source) = frame.grow(required.saturating_sub(frame.retained_bytes())) {
        drop(frame);
        return reused_hash_refusal(source);
    }
    if projection_checkpoint()
        .map_err(ReusedHashRefusal::Projection)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(AdmittedStoredHash(frame)))
}

fn reused_hash_refusal<Admission, Ready>(
    source: Admission,
) -> Result<ControlFlow<(), Ready>, ReusedHashRefusal<Admission>> {
    if projection_checkpoint()
        .map_err(ReusedHashRefusal::Projection)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    Err(ReusedHashRefusal::Admission(source))
}

fn reused_hash_workspace<A: ResourceAdmission + ?Sized, const PASSIVE: bool>()
-> Result<u64, precision_wire_model::ProjectionError> {
    type Owner<'memory, 'resources, A, const PASSIVE: bool> =
        AdmittedStoredHash<'memory, 'resources, A, PASSIVE>;
    if PASSIVE {
        // The owner moves through the hash. Only the passive preflight
        // borrows it, before the hasher starts.
        let active = size_of::<Owner<'_, '_, A, true>>() + passive_hash_workspace();
        let returning = size_of::<(Owner<'_, '_, A, true>, ReusedHashReply<A::Error>)>();
        return precision_wire_model::checked_workspace_size(0, &[active.max(returning)]);
    }
    let polling = size_of::<&[u8]>()
        + size_of::<&ScopedMemory<'_, A>>()
        + stored_hash_checkpoint_reply_bytes::<A>().max(size_of::<
            Result<ControlFlow<()>, ReusedHashRefusal<A::Error>>,
        >());
    let stepping = size_of::<(&[u8], &[u8])>();
    let active = size_of::<InputIdentityHasher>() + polling.max(stepping);
    let digest = size_of::<ReusedHashReply<A::Error>>();
    precision_wire_model::checked_workspace_size(
        0,
        &[
            size_of::<AdmittedStoredHash<'_, '_, A, PASSIVE>>(),
            size_of::<&AdmittedStoredHash<'_, '_, A, PASSIVE>>(),
            active.max(digest),
        ],
    )
}

fn stored_hash_workspace<A: ResourceAdmission + ?Sized, E>(
    checkpoint: usize,
) -> Result<u64, precision_wire_model::ProjectionError> {
    let reply = size_of::<Result<ControlFlow<(), InputIdentity>, E>>();
    // At a checkpoint the processed window has ended. The unread slice
    // and the typed checkpoint result occupy the hashing phase together.
    let polling = size_of::<&[u8]>() + size_of::<Result<ControlFlow<()>, E>>();
    let stepping = size_of::<(&[u8], &[u8])>();
    let active = size_of::<InputIdentityHasher>()
        + size_of::<MemoryReservation<'_, '_, A>>()
        + polling.max(stepping).max(reply);
    let admission = size_of::<&[u8]>()
        + size_of::<Result<MemoryReservation<'_, '_, A>, A::Error>>()
        + size_of::<Result<ControlFlow<()>, precision_wire_model::ProjectionError>>();
    precision_wire_model::checked_workspace_size(0, &[active.max(admission), checkpoint])
}

pub(in crate::derived) fn passive_hash_workspace() -> usize {
    let polling = size_of::<&[u8]>()
        + size_of::<Result<ControlFlow<()>, precision_wire_model::ProjectionError>>();
    let stepping = size_of::<(&[u8], &[u8])>();
    let active = size_of::<InputIdentityHasher>() + polling.max(stepping);
    active.max(size_of::<
        Result<ControlFlow<(), InputIdentity>, precision_wire_model::ProjectionError>,
    >())
}

/// Hashes an already admitted source whose execution checks have no provider effects.
pub(in crate::derived) fn hash_passive_stored_bytes<A: ResourceAdmission + ?Sized>(
    bytes: &[u8],
    frame: &MemoryReservation<'_, '_, A>,
) -> Result<ControlFlow<(), Option<InputIdentity>>, precision_wire_model::ProjectionError> {
    if !has_passive_hash_workspace(frame) {
        return Ok(ControlFlow::Continue(None));
    }
    hash_inert_stored_bytes(bytes).map(|flow| flow.map_continue(Some))
}

fn has_passive_hash_workspace<A: ResourceAdmission + ?Sized>(
    frame: &MemoryReservation<'_, '_, A>,
) -> bool {
    frame
        .workspace()
        .admission()
        .local_source_checkpoint_is_inert()
        && frame.retained_bytes() >= passive_hash_workspace() as u64
}

fn hash_inert_stored_bytes(
    bytes: &[u8],
) -> Result<ControlFlow<(), InputIdentity>, ProjectionError> {
    hash_admitted_bytes(bytes, || {
        if projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        projection_checkpoint()
    })
}

fn hash_admitted_bytes<E>(
    mut bytes: &[u8],
    mut checkpoint: impl FnMut() -> Result<ControlFlow<()>, E>,
) -> Result<ControlFlow<(), InputIdentity>, E> {
    if checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let mut hasher = InputIdentityHasher::new();
    while !bytes.is_empty() {
        {
            let width = bytes.len().min(STORED_HASH_CHECKPOINT_BYTES);
            let (chunk, pending) = bytes.split_at(width);
            bytes = pending;
            hasher.update(chunk);
        }
        if checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
    }
    Ok(ControlFlow::Continue(hasher.finish()))
}

pub(in crate::derived) fn stored_hash_checkpoint<A>(
    memory: &ScopedMemory<'_, A>,
) -> Result<ControlFlow<()>, DerivedError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    stored_hash_checkpoint_with(memory, DerivedError::from, Into::into)
}

pub(in crate::derived) const fn stored_hash_checkpoint_reply_bytes<
    A: ResourceAdmission + ?Sized,
>() -> usize {
    size_of::<Result<ControlFlow<(), Option<Result<(), A::Error>>>, ProjectionError>>()
}

pub(in crate::derived) fn stored_hash_checkpoint_with<A, E>(
    memory: &ScopedMemory<'_, A>,
    projection: impl Fn(ProjectionError) -> E,
    admission: impl FnOnce(A::Error) -> E,
) -> Result<ControlFlow<()>, E>
where
    A: ResourceAdmission + ?Sized,
{
    if projection_checkpoint().map_err(&projection)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let external = match projection_checkpoint_after(memory.admission().local_source_checkpoint()) {
        Ok(ControlFlow::Continue(external)) => external,
        Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
        Err(source) => return Err(projection(source)),
    };
    external.transpose().map_err(admission)?;
    Ok(ControlFlow::Continue(()))
}

/// Hashes canonical identity bytes under the caller's memory admission.
pub(crate) fn hash_value(
    value: &dyn WireValue,
    memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
) -> Result<InputIdentity, DerivedError> {
    let _reservation = memory.reserve(IDENTITY_HASH_BYTES).map_err(Into::into)?;
    let mut hash = HashSink::new();
    // TODO: Admit canonical traversal and propagate the caller checkpoint.
    emit_scoped(value, EmissionMode::Identity, &mut hash)?;
    Ok(hash.finish())
}

/// Hashes canonical identity bytes with the caller's original checkpoint.
pub(crate) fn hash_value_checked<A>(
    value: &dyn WireValue,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), InputIdentity>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let checked = checkpoint();
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    checked?;
    let frame = memory
        .checked_bytes(
            IDENTITY_HASH_BYTES,
            size_of::<precision_resource_bounds::MemoryReservation<'_, '_, A>>() as u64,
        )
        .and_then(|bytes| {
            memory.checked_bytes(
                bytes,
                size_of::<Result<ControlFlow<(), InputIdentity>, JournalError>>() as u64,
            )
        })
        .map_err(Into::<DerivedError>::into)?;
    let _reservation = memory.reserve(frame).map_err(Into::<DerivedError>::into)?;
    let mut hash = HashSink::new();
    let emitted = emit_scoped_checked(value, EmissionMode::Identity, &mut hash, memory, checkpoint)
        .map_err(checked_emission_failure::<A>)?;
    if emitted.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(hash.finish()))
}
