use std::{convert::Infallible, num::NonZeroU16, ops::ControlFlow};

use precision_resource_bounds::{
    EnumCount, IntoEnumIterator, MemoryReservation, ResourceAdmission, ResourceBound, ScopedMemory,
};
use precision_wire_model::{ProjectionError, checked_workspace_size, projection_checkpoint};

use super::SourceDocument;
use super::element::{decimal_workspace_bytes, read_canonical_decimal};
use super::value::{checkpoint_reply_bytes, source_checkpoint_at, source_checkpoint_support_at};
use crate::codec::source::SourceFlow;
use crate::codec::{ScratchReservationError, SourceError};

const _: () = assert!(ResourceBound::COUNT <= u32::BITS as usize);

const CANONICAL_NAME_MASK: u32 = canonical_name_mask();

const fn canonical_name_mask() -> u32 {
    let mut members = 0;
    let mut rest: &[ResourceBound] = ResourceBound::ALL;
    while let [bound, following @ ..] = rest {
        let name = bound.name().as_bytes();
        let mut unread = name;
        while let [byte, after @ ..] = unread
            && (byte.is_ascii_alphanumeric() || matches!(*byte, b'_' | b'-'))
        {
            unread = after;
        }
        if unread.is_empty() {
            members |= bit(*bound);
        }
        rest = following;
    }
    members
}

#[derive(Clone, Copy)]
struct ResourcePrefix<'source> {
    bytes: &'source [u8],
    members: u32,
}

/// Membership of a complete canonical stored resource map.
#[derive(Clone, Copy, Debug)]
pub struct StoredResourceMembership(u32);

impl StoredResourceMembership {
    /// Workspace for membership when checkpoints have no provider effects.
    pub fn workspace<A: ResourceAdmission + ?Sized>() -> usize {
        let scan =
            MEMBER_WORKSPACE + size_of::<(&mut u32, Option<ResourceBound>)>() + size_of::<u32>();
        // The literal prefix check ends before the provider's reply.
        let preparation =
            size_of::<(&[u8], &ScopedMemory<'_, A>)>() + checkpoint_reply_bytes::<A, Infallible>();
        let completed = size_of::<(u32, bool, Result<ControlFlow<()>, ProjectionError>)>();
        scan.max(preparation).max(completed)
    }

    /// Vacant caller storage needed before and after the checked scan.
    pub fn checkpoint_workspace<A: ResourceAdmission + ?Sized>() -> usize {
        let selection = size_of::<
            Result<ControlFlow<(), Option<(u32, usize)>>, SourceError<A::Error, Infallible>>,
        >();
        let check = checkpoint_reply_bytes::<A, Infallible>() + size_of::<(u32, usize)>();
        selection.max(check)
            + size_of::<(&mut MemoryReservation<'_, '_, A>, &[u8], u64)>()
            + size_of::<&ScopedMemory<'_, A>>()
    }

    /// Resource names present in the exact record.
    pub fn bounds(self) -> impl Iterator<Item = ResourceBound> {
        ResourceBound::iter().filter(move |bound| self.0 & bit(*bound) != 0)
    }

    /// Reads just the membership in already-admitted scratch on the original account.
    ///
    /// Unsupported or incomplete maps can be replayed by the caller's ordinary reader.
    ///
    /// # Errors
    /// An original source checkpoint or pending projection failure.
    pub fn read<A: ResourceAdmission + ?Sized>(
        bytes: &[u8],
        phase: &MemoryReservation<'_, '_, A>,
    ) -> Result<ControlFlow<(), Option<Self>>, SourceError<A::Error, Infallible>> {
        if projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let memory = phase.workspace();
        let admission = memory.admission();
        if !admission.local_source_checkpoint_is_inert()
            || !admission.shares_live_and_source_admission()
            || phase.retained_bytes() < Self::workspace::<A>() as u64
        {
            return Ok(ControlFlow::Continue(None));
        }
        if bytes.first() != Some(&b'{') {
            return Ok(projection_checkpoint()?.map_continue(|()| None));
        }
        let ControlFlow::Continue(supported) =
            source_checkpoint_support_at::<A, Infallible>(memory, || 0)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if !supported {
            return Ok(ControlFlow::Continue(None));
        }
        let mut members = 0;
        let scanned = scan_members(
            bytes,
            |_| Ok::<_, Infallible>(ControlFlow::Continue(())),
            |bound| members |= bit(bound),
        )
        .unwrap_or_else(|never| match never {});
        let complete = matches!(scanned, ControlFlow::Continue(Some([])));
        Ok(projection_checkpoint()?.map_continue(|()| complete.then_some(Self(members))))
    }

    /// Reads membership with the original provider checkpoints on the caller's guard.
    /// The caller identifies vacant storage after any other live state is accounted for.
    /// Temporary scan growth is released before the terminal source check.
    ///
    /// # Errors
    /// An original admission or source checkpoint refusal.
    pub fn read_checkpointed<A: ResourceAdmission + ?Sized>(
        bytes: &[u8],
        phase: &mut MemoryReservation<'_, '_, A>,
        vacant: u64,
    ) -> Result<ControlFlow<(), Option<Self>>, SourceError<A::Error, Infallible>> {
        if projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let memory = phase.workspace();
        if !memory.admission().shares_live_and_source_admission()
            || vacant < Self::checkpoint_workspace::<A>() as u64
            || vacant > phase.retained_bytes()
        {
            return Err(SourceError::ScratchPreparation {
                offset: 0,
                source: ScratchReservationError::Layout,
            });
        }
        let ControlFlow::Continue(supported) = prepare_prefix(bytes, memory, 0)? else {
            return Ok(ControlFlow::Break(()));
        };
        if !supported {
            return Ok(ControlFlow::Continue(None));
        }
        let workspace = prefix_workspace::<A>(size_of::<(&ScopedMemory<'_, A>, usize)>())?;
        let growing = checked_workspace_size(
            workspace,
            &[size_of::<(&mut MemoryReservation<'_, '_, A>, u64, bool)>()],
        )?;
        let extra = growing.saturating_sub(vacant);
        let admitted = phase.grow(extra);
        let grew = admitted.is_ok();
        let selected = (|| -> Result<_, SourceError<A::Error, Infallible>> {
            if projection_checkpoint()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            admitted.map_err(|source| SourceError::Admission { offset: 0, source })?;
            let length = bytes.len();
            read_prefix(bytes, move |remaining| {
                source_checkpoint_at(memory, || length - remaining)
            })
            .map(|scanned| {
                scanned.map_continue(|prefix| {
                    prefix.map(|prefix| (prefix.members, prefix.bytes.len()))
                })
            })
        })();
        if grew {
            let released = phase.shrink(extra);
            debug_assert!(released);
        }
        let (members, consumed) = match selected? {
            ControlFlow::Continue(Some(found)) => found,
            ControlFlow::Continue(None) => return Ok(ControlFlow::Continue(None)),
            ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
        };
        Ok(source_checkpoint_at(memory, || consumed)?
            .map_continue(|()| (consumed == bytes.len()).then_some(Self(members))))
    }
}

/// Exact canonical resource names and unsigned decimal limits, proved under one source account.
#[derive(Debug)]
pub struct StoredResourceMap<'source, 'workspace, 'resources, A: ResourceAdmission + ?Sized> {
    bytes: &'source [u8],
    members: u32,
    _reservation: MemoryReservation<'workspace, 'resources, A>,
}

impl<'source, A: ResourceAdmission + ?Sized> StoredResourceMap<'source, '_, '_, A> {
    /// Original canonical record or subvalue, including both object delimiters.
    #[must_use]
    pub const fn bytes(&self) -> &'source [u8] {
        self.bytes
    }

    /// Resource names present in the exact record.
    pub fn bounds(&self) -> impl Iterator<Item = ResourceBound> + '_ {
        ResourceBound::iter().filter(|bound| self.members & bit(*bound) != 0)
    }
}

/// Recognizes a complete canonical stored resource map under the original admission.
/// An unrecognized record remains available to the ordinary checked model and its diagnostics.
///
/// # Errors
/// Original admission or checked source checkpoint refusal.
pub fn open_stored_resource_map<'source, 'workspace, 'resources, A: ResourceAdmission + ?Sized>(
    bytes: &'source [u8],
    memory: &'workspace ScopedMemory<'resources, A>,
) -> SourceFlow<Option<StoredResourceMap<'source, 'workspace, 'resources, A>>, A::Error> {
    open_resource_prefix(bytes, memory, 0, |offset| {
        source_checkpoint_at(memory, || offset)
    })
    .map(|result| result.map_continue(|map| map.filter(|map| map.bytes().len() == bytes.len())))
}

pub(super) fn open_resource_prefix<
    'source,
    'workspace,
    'resources,
    A: ResourceAdmission + ?Sized,
>(
    bytes: &'source [u8],
    memory: &'workspace ScopedMemory<'resources, A>,
    offset: usize,
    mut checkpoint: impl FnMut(usize) -> Result<ControlFlow<()>, SourceError<A::Error, Infallible>>,
) -> SourceFlow<Option<StoredResourceMap<'source, 'workspace, 'resources, A>>, A::Error> {
    let ControlFlow::Continue(supported) = prepare_prefix(bytes, memory, offset)? else {
        return Ok(ControlFlow::Break(()));
    };
    if !supported {
        return Ok(ControlFlow::Continue(None));
    }
    let workspace = checked_workspace_size(
        prefix_workspace::<A>(size_of_val(&checkpoint))?,
        &[size_of::<MemoryReservation<'_, '_, A>>()],
    )?;
    let scan = memory.reserve(workspace);
    if projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let mut scan = scan.map_err(|source| SourceError::Admission { offset, source })?;
    let ControlFlow::Continue(parsed) = read_prefix(bytes, |remaining| {
        checkpoint(offset + (bytes.len() - remaining))
    })?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let Some(parsed) = parsed else {
        return Ok(ControlFlow::Continue(None));
    };
    let resident = size_of::<StoredResourceMap<'_, '_, '_, A>>() as u64;
    let reservation = if memory.admission().shares_live_and_source_admission() {
        let transfer = if resident > workspace {
            scan.grow(resident - workspace)
        } else {
            let released = scan.shrink(workspace - resident);
            debug_assert!(released);
            Ok(())
        };
        if projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        transfer.map_err(|source| SourceError::Admission { offset, source })?;
        scan
    } else {
        let reservation = memory.reserve(resident);
        if projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let reservation =
            reservation.map_err(|source| SourceError::Admission { offset, source })?;
        drop(scan);
        reservation
    };
    let proof = StoredResourceMap {
        bytes: parsed.bytes,
        members: parsed.members,
        _reservation: reservation,
    };
    Ok(checkpoint(offset + proof.bytes.len())?.map_continue(|()| Some(proof)))
}

/// Prepares the original resource-map scanner under its source authority.
pub(super) fn prepare_prefix<A: ResourceAdmission + ?Sized>(
    bytes: &[u8],
    memory: &ScopedMemory<'_, A>,
    offset: usize,
) -> Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible>> {
    if projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    if bytes.first() != Some(&b'{') {
        return Ok(ControlFlow::Continue(false));
    }
    let support = memory.admission().local_source_checkpoint();
    if projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let Some(admitted) = support else {
        // This provider requires separate source scratch grants from the ordinary model.
        return Ok(ControlFlow::Continue(false));
    };
    admitted.map_err(|source| SourceError::Admission { offset, source })?;
    Ok(ControlFlow::Continue(true))
}

pub(super) fn prefix_workspace<A: ResourceAdmission + ?Sized>(
    checkpoint: usize,
) -> Result<u64, precision_wire_model::ProjectionError> {
    let member = MEMBER_WORKSPACE as u64;
    let checking = checkpoint_reply_bytes::<A, Infallible>() + size_of::<usize>();
    let returning = size_of::<
        Result<ControlFlow<(), Option<ResourcePrefix<'_>>>, SourceError<A::Error, Infallible>>,
    >();
    checked_workspace_size(
        member.max(checking.max(returning) as u64),
        &[
            checkpoint,
            size_of::<(&mut (), usize, usize)>(),
            size_of::<&mut u32>(),
            size_of::<(&[u8], &[u8], u32, Option<ResourceBound>)>(),
        ],
    )
}

const MEMBER_WORKSPACE: usize = {
    let name = size_of::<(&str, ResourceBound)>() + size_of::<Option<&[u8]>>();
    let selected = size_of::<Option<(&[u8], ResourceBound)>>();
    let names =
        size_of::<u8>() + size_of::<&[u8]>() + if name > selected { name } else { selected };
    let decimal = size_of::<ResourceBound>() + decimal_workspace_bytes();
    if names > decimal { names } else { decimal }
};

pub(super) fn proof_prefix_workspace() -> Result<u64, precision_wire_model::ProjectionError> {
    checked_workspace_size(
        MEMBER_WORKSPACE as u64,
        &[size_of::<usize>(), size_of::<Option<ResourceBound>>()],
    )
}

/// Proves a complete canonical prefix using the selection's pending reply.
pub(super) fn prove_prefix(bytes: &[u8], available: usize) -> Option<NonZeroU16> {
    if available >= size_of::<&[u8]>() && bytes.starts_with(b"{}") {
        return NonZeroU16::new(2);
    }
    if proof_prefix_workspace().ok()? > available as u64 {
        return None;
    }
    let length = bytes.len();
    let scan = scan_members(
        bytes,
        |_| Ok::<_, Infallible>(ControlFlow::Continue(())),
        |_| {},
    );
    let ControlFlow::Continue(Some(tail)) = scan.unwrap_or_else(|never| match never {}) else {
        return None;
    };
    u16::try_from(length - tail.len())
        .ok()
        .and_then(NonZeroU16::new)
}

pub(super) fn observed_prefix_workspace<A: ResourceAdmission + ?Sized>() -> usize {
    let visiting = checkpoint_reply_bytes::<A, Infallible>().max(size_of::<Option<&u8>>());
    visiting + size_of::<(&SourceDocument<'_, '_, '_, A>, (u16, u16), u16, u16)>()
}

/// Replays the source checkpoints of a canonical map proved in the same layout.
#[expect(
    clippy::indexing_slicing,
    reason = "the proved prefix lies within the document"
)]
pub(super) fn replay_proved_prefix<A: ResourceAdmission + ?Sized>(
    document: &SourceDocument<'_, '_, '_, A>,
    (start, end): (u16, u16),
) -> Result<ControlFlow<()>, SourceError<A::Error, Infallible>> {
    let ControlFlow::Continue(supported) =
        source_checkpoint_support_at::<A, Infallible>(document.memory, move || usize::from(start))?
    else {
        return Ok(ControlFlow::Break(()));
    };
    if !supported {
        return Err(precision_wire_model::ProjectionError::MissingScratchCheckpoint.into());
    }
    if projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let mut next = start + 1;
    // The accepted names and decimal strings cannot contain a comma or brace.
    while next < end - 1 {
        if source_checkpoint_at::<A, Infallible>(document.memory, move || usize::from(next))?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        while next < end - 1 && document.bytes[usize::from(next)] != b',' {
            next += 1;
        }
        if next < end - 1 {
            next += 1;
        }
    }
    if projection_checkpoint()?.is_break()
        || source_checkpoint_at::<A, Infallible>(document.memory, move || usize::from(end))?
            .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    source_checkpoint_at::<A, Infallible>(document.memory, move || usize::from(start))
}

/// Checks the original prefix while the caller retains its admitted phase.
pub(super) fn validate_prefix<A: ResourceAdmission + ?Sized>(
    bytes: &[u8],
    offset: usize,
    mut checkpoint: impl FnMut(usize) -> Result<ControlFlow<()>, SourceError<A::Error, Infallible>>,
) -> Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible>> {
    let ControlFlow::Continue(parsed) = read_prefix(bytes, |remaining| {
        checkpoint(offset + (bytes.len() - remaining))
    })?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let Some(parsed) = parsed else {
        return Ok(ControlFlow::Continue(false));
    };
    if projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    Ok(checkpoint(offset + parsed.bytes.len())?.map_continue(|()| true))
}

fn read_prefix<E>(
    source: &[u8],
    checkpoint: impl FnMut(usize) -> Result<ControlFlow<()>, E>,
) -> Result<ControlFlow<(), Option<ResourcePrefix<'_>>>, E> {
    let mut members = 0;
    let selected = scan_members(source, checkpoint, |bound| members |= bit(bound))?;
    Ok(selected.map_continue(|tail| {
        tail.map(|tail| ResourcePrefix {
            bytes: super::before_tail(source, tail),
            members,
        })
    }))
}

fn scan_members<E>(
    source: &[u8],
    mut checkpoint: impl FnMut(usize) -> Result<ControlFlow<()>, E>,
    mut observe: impl FnMut(ResourceBound),
) -> Result<ControlFlow<(), Option<&[u8]>>, E> {
    let Some(mut body) = source.strip_prefix(b"{") else {
        return Ok(ControlFlow::Continue(None));
    };
    let mut previous: Option<ResourceBound> = None;
    if !body.starts_with(b"}") {
        loop {
            if checkpoint(body.len())?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            let Some((bound, tail)) = member(body) else {
                return Ok(ControlFlow::Continue(None));
            };
            if previous.is_some_and(|last| last.name() >= bound.name()) {
                return Ok(ControlFlow::Continue(None));
            }
            observe(bound);
            previous = Some(bound);
            body = tail;
            if let Some(next) = body.strip_prefix(b",") {
                body = next;
            } else {
                break;
            }
        }
    }
    Ok(ControlFlow::Continue(body.strip_prefix(b"}")))
}

fn member(body: &[u8]) -> Option<(ResourceBound, &[u8])> {
    let key = body.strip_prefix(b"\"")?;
    let mut index = 0_u8;
    while let Some(&bound) = ResourceBound::ALL.get(usize::from(index)) {
        let name = bound.name();
        if CANONICAL_NAME_MASK & bit(bound) != 0
            && let Some(digits) = key
                .strip_prefix(name.as_bytes())
                .and_then(|rest| rest.strip_prefix(b"\":\""))
        {
            let (_, tail) = read_canonical_decimal(digits)?;
            return Some((bound, tail.strip_prefix(b"\"")?));
        }
        index += 1;
    }
    None
}

const fn bit(bound: ResourceBound) -> u32 {
    1 << (bound as u32)
}

#[cfg(test)]
mod tests;
