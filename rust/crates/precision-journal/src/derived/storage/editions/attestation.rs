use std::{convert::Infallible, ops::ControlFlow};

use precision_binary_model::InputIdentity;
use precision_project_format::{
    CanonicalStoredRoot, SourceError, StoredResourceMap, StoredResourceMembership,
    open_stored_resource_map,
};
use precision_resource_bounds::{MemoryReservation, ScopedMemory};
use precision_resource_bounds::{
    ResourceAdmission, ResourceBound, ResourceBoundError, RunAttestation,
};
use precision_wire_model::{Projection, SourceNode};
#[cfg(test)]
use strum::{EnumCount, IntoEnumIterator};

use super::super::emission::{
    hash_canonical_row, hash_passive_stored_bytes, hash_stored_bytes, passive_hash_workspace,
    stored_hash_checkpoint,
};
use super::super::stored_row::{
    AttestationSourceOwner, open_bound_attestation, replay_source_failure, row_failure,
};
use super::ScopedOutcome;
use crate::derived::recipe::ResourceMembers;
use crate::{DerivedError, UnverifiedFigure, UnverifiedOperation};

/// Validated consumed-resource membership retaining its caller-owned memory grant.
#[derive(Debug)]
pub(super) struct ReservedAttestationFacts<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    members: ResourceMembers,
    _reservation: MemoryReservation<'memory, 'resources, A>,
}

impl<A: ResourceAdmission + ?Sized> ReservedAttestationFacts<'_, '_, A> {
    /// Whether the original producing row consumed this resource.
    #[cfg(test)]
    pub(super) fn contains(&self, bound: ResourceBound) -> bool {
        self.members.contains(bound)
    }

    pub(super) fn first_overlap(&self, identity_bounds: ResourceMembers) -> Option<ResourceBound> {
        identity_bounds.first_overlap(self.members)
    }
}

/// Checks the exact physical extent of an attestation whose owner was established.
pub(super) fn check_extent<A>(
    (key, value): (&[u8], &[u8]),
    memory: &ScopedMemory<'_, A>,
) -> Result<ControlFlow<(), Option<ScopedOutcome>>, DerivedError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let extent = crate::derived::accounting::row_bytes(key, value);
    let admitted = memory.admission().check_pass_memory_extent(extent);
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    match admitted.transpose().map_err(Into::<DerivedError>::into) {
        Ok(_) => Ok(ControlFlow::Continue(None)),
        Err(DerivedError::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            limit,
            attempted,
        })) if attempted == extent => Ok(ControlFlow::Continue(Some(ScopedOutcome::new(
            UnverifiedOperation::AttestationRow,
            limit,
            UnverifiedFigure::Exact(extent),
        )))),
        Err(cause) => Err(cause),
    }
}

/// Validates original attestation bytes and retains fixed membership without an owned map.
pub(super) fn read_source<'memory, 'resources, A>(
    bytes: &[u8],
    expected: &InputIdentity,
    memory: &'memory ScopedMemory<'resources, A>,
    owner: Option<AttestationSourceOwner<'_>>,
    pending: Option<(&mut MemoryReservation<'memory, 'resources, A>, usize)>,
) -> Result<ControlFlow<(), ReservedAttestationFacts<'memory, 'resources, A>>, DerivedError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let result_bytes = size_of::<ReservedAttestationFacts<'_, '_, A>>() as u64;
    let mut reservation = memory.reserve(result_bytes).map_err(Into::into)?;
    let policy = memory.admission();
    if let Some((frame, capacity)) = pending
        && std::ptr::eq(memory, frame.workspace())
        && policy.shares_live_and_source_admission()
        && policy.local_source_checkpoint_is_inert()
        && policy.live_memory_admission_is_passive()
        && capacity as u64 <= frame.retained_bytes()
    {
        // Establish the original reply admission first. The passive
        // reader can release that empty owner while using the point reply.
        drop(reservation);
        let ControlFlow::Continue(members) =
            read_on_attestation_reply(bytes, expected, frame, capacity)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        reservation = memory.reserve(result_bytes).map_err(Into::into)?;
        if let Some(members) = members {
            return Ok(ControlFlow::Continue(ReservedAttestationFacts {
                members,
                _reservation: reservation,
            }));
        }
    }
    let ControlFlow::Continue(recognized) = recognize_map(bytes, memory)? else {
        return Ok(ControlFlow::Break(()));
    };
    if let Some(members) = recognized {
        let hash_bytes = size_of::<&InputIdentity>()
            + size_of::<Result<ControlFlow<(), InputIdentity>, DerivedError>>();
        let digest = memory.reserve(hash_bytes as u64);
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _digest = digest.map_err(Into::<DerivedError>::into)?;
        // Recognition proved the complete immutable row. Only its membership
        // remains while the original bytes enter the identity hash.
        let ControlFlow::Continue(identity) =
            hash_stored_bytes(bytes, memory, stored_hash_checkpoint)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        require_identity(expected, identity)?;
        return Ok(ControlFlow::Continue(ReservedAttestationFacts {
            members,
            _reservation: reservation,
        }));
    }
    let ControlFlow::Continue(members) = project_members(bytes, expected, memory, owner)? else {
        return Ok(ControlFlow::Break(()));
    };
    Ok(ControlFlow::Continue(ReservedAttestationFacts {
        members,
        _reservation: reservation,
    }))
}

/// Membership of a row spelled in the fixed literal form, absent for any other spelling.
fn recognize_map<A>(
    bytes: &[u8],
    memory: &ScopedMemory<'_, A>,
) -> Result<ControlFlow<(), Option<ResourceMembers>>, DerivedError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let output = size_of::<
        Result<
            ControlFlow<(), Option<StoredResourceMap<'_, '_, '_, A>>>,
            SourceError<A::Error, Infallible>,
        >,
    >();
    let proof = size_of::<StoredResourceMap<'_, '_, '_, A>>();
    let error = size_of::<SourceError<A::Error, Infallible>>();
    let handoff = (output - proof).max(error);
    let _recognition = memory
        .reserve((size_of::<&InputIdentity>() + handoff) as u64)
        .map_err(Into::<DerivedError>::into)?;
    match open_stored_resource_map(bytes, memory) {
        Ok(ControlFlow::Continue(validated)) => Ok(ControlFlow::Continue(
            validated.map(|map| map.bounds().collect()),
        )),
        Ok(ControlFlow::Break(())) => Ok(ControlFlow::Break(())),
        Err(source) => Err(replay_source_failure(source)),
    }
}

/// Validates the complete row, then collects the bounds its members name.
fn project_members<A>(
    bytes: &[u8],
    expected: &InputIdentity,
    memory: &ScopedMemory<'_, A>,
    owner: Option<AttestationSourceOwner<'_>>,
) -> Result<ControlFlow<(), ResourceMembers>, DerivedError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let projection_bytes = precision_wire_model::checked_workspace_size(
        0,
        &[
            size_of::<ResourceMembers>(),
            size_of::<CanonicalStoredRoot<'_, '_, '_, A, RunAttestation>>(),
            size_of::<Option<DerivedError>>(),
            size_of::<Result<Projection, SourceError<A::Error, Infallible>>>(),
            size_of::<&InputIdentity>(),
            size_of::<Option<AttestationSourceOwner<'_>>>(),
            size_of::<Result<ControlFlow<(), ReservedAttestationFacts<'_, '_, A>>, DerivedError>>(),
        ],
    )
    .map_err(DerivedError::from)?;
    let _temporary = memory.reserve(projection_bytes).map_err(Into::into)?;
    let ControlFlow::Continue(row) = open_bound_attestation(bytes, memory, owner)? else {
        return Ok(ControlFlow::Break(()));
    };
    let ControlFlow::Continue(identity) = hash_canonical_row(&row)? else {
        return Ok(ControlFlow::Break(()));
    };
    require_identity(expected, identity)?;
    let mut members = ResourceMembers::default();
    let mut failure = None;
    let outcome = row
        .project_source(&mut |context, node| {
            let SourceNode::Object(object) = node else {
                failure = Some(row_failure(AttestationSourceError::NotObject));
                return ControlFlow::Break(());
            };
            object.visit_member_occurrences(&mut |name, _| {
                let bound = match ResourceBound::from_wire_name_in(name, context) {
                    Ok(ControlFlow::Continue(Some(bound))) => bound,
                    Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
                    Ok(ControlFlow::Continue(None)) => {
                        failure = Some(row_failure(AttestationSourceError::UnknownBound {
                            decoded_bytes: name.utf8_len(),
                        }));
                        return ControlFlow::Break(());
                    }
                    Err(source) => {
                        failure = Some(DerivedError::from(source));
                        return ControlFlow::Break(());
                    }
                };
                members.insert(bound);
                ControlFlow::Continue(())
            })
        })
        .map_err(replay_source_failure)?;
    if let Some(source) = failure {
        return Err(source);
    }
    if outcome == Projection::Stopped {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(members))
}

fn read_on_attestation_reply<A>(
    bytes: &[u8],
    expected: &InputIdentity,
    frame: &mut MemoryReservation<'_, '_, A>,
    capacity: usize,
) -> Result<ControlFlow<(), Option<ResourceMembers>>, DerivedError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let membership = StoredResourceMembership::workspace::<A>().max(size_of::<
        Result<
            ControlFlow<(), Option<StoredResourceMembership>>,
            SourceError<A::Error, Infallible>,
        >,
    >());
    let hashing = passive_hash_workspace() + size_of::<ResourceMembers>();
    let delivery = size_of::<Result<ControlFlow<(), Option<ResourceMembers>>, DerivedError>>();
    let checking = size_of::<InputIdentity>() + size_of::<Result<(), DerivedError>>();
    let workspace = membership.max(hashing).max(delivery).max(checking)
        + size_of::<(&InputIdentity, &mut MemoryReservation<'_, '_, A>)>();
    let extra = workspace.saturating_sub(capacity) as u64;
    let extended = frame.grow(extra);
    let grew = extended.is_ok();
    let result = (|| {
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        extended.map_err(Into::<DerivedError>::into)?;
        let ControlFlow::Continue(selected) =
            StoredResourceMembership::read(bytes, frame).map_err(replay_source_failure)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let Some(members) = selected.map(|selected| selected.bounds().collect::<ResourceMembers>())
        else {
            return Ok(ControlFlow::Continue(None));
        };
        let hashing = frame.grow(0);
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        hashing.map_err(Into::<DerivedError>::into)?;
        let ControlFlow::Continue(identity) = hash_passive_stored_bytes(bytes, frame)? else {
            return Ok(ControlFlow::Break(()));
        };
        let Some(identity) = identity else {
            return Ok(ControlFlow::Continue(None));
        };
        require_identity(expected, identity)?;
        Ok(ControlFlow::Continue(Some(members)))
    })();
    if grew {
        let released = frame.shrink(extra);
        debug_assert!(released);
    }
    result
}

fn require_identity(expected: &InputIdentity, actual: InputIdentity) -> Result<(), DerivedError> {
    if &actual != expected {
        return Err(row_failure(AttestationSourceError::Identity {
            expected: *expected,
            actual,
        }));
    }
    Ok(())
}

#[derive(Debug, thiserror::Error)]
pub(super) enum AttestationSourceError {
    #[error("attestation identity {actual} differs from producing binding {expected}")]
    Identity {
        expected: InputIdentity,
        actual: InputIdentity,
    },
    #[error("validated attestation is not an object")]
    NotObject,
    #[error("validated attestation has an unknown {decoded_bytes}-byte resource name")]
    UnknownBound { decoded_bytes: usize },
}

#[cfg(test)]
mod tests;
