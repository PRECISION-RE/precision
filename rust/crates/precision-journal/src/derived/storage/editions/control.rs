use std::ops::ControlFlow;

use precision_binary_model::{
    InputIdentity, InputIdentityParseError, InputIdentitySourceError, SHA256_HEX_CHARS,
};
use precision_claims::NamespaceId;
use precision_project_format::{
    CanonicalStoredMembers, EmissionError, EmissionMode, EmissionSink, ModelSourceError,
    StoredObjectModel, open_stored_object,
};
use precision_resource_bounds::ResourceAdmission;
use precision_resource_bounds::{MemoryReservation, ScopedMemory};
use precision_store::{StoreError, StoreRead, TableName, VisitOutcome};
use precision_wire_model::{
    CollectionSourceError, ModelProjectionError, ObjectModelError, Projection, ProjectionError,
};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

use super::super::cursor::namespace_from_digest;
use super::super::emission::{
    stored_hash_checkpoint, stored_hash_checkpoint_reply_bytes, stored_hash_checkpoint_with,
};
use super::super::keys::NAMESPACE_KEY_LEN;
use super::super::stored_row::{open_control_row, replay_source_failure, row_failure};
use super::error::{ControlProjectionError, ControlReadError};
use super::identity::EditionIdentity;
use super::location::EDITION_KEY_BYTES;
use crate::NamespaceState;
use crate::derived::FamilyTables;
use crate::schema::FamilyGeneration;
use crate::{DerivedError, JournalError, NamespaceSource};

pub(super) mod verified_metadata;

const CONTROL_PROJECTION_BYTES: u64 = (size_of::<[&[u8]; 3]>()
    + size_of::<Result<ControlReferences, DerivedError>>()
    + size_of::<Result<InputIdentity, InputIdentityParseError>>()
    + size_of::<Result<&str, std::str::Utf8Error>>()
    + size_of::<[InputIdentity; 2]>()) as u64;

// One digest is decoded for both roles. The output references already have
// their own grant at both callers of project_references.
const CURRENT_DIGEST_WORKSPACE: usize = size_of::<&[u8; SHA256_HEX_CHARS]>()
    + size_of::<Result<&[u8], base16ct::Error>>()
    + size_of::<[u8; SHA256_HEX_CHARS / 2]>();

const CURRENT_CONTROL_SYNTAX: usize = {
    let structure = size_of::<(&[u8; SHA256_HEX_CHARS], &[u8; SHA256_HEX_CHARS], &[u8])>();
    let digits = size_of::<(&[u8; SHA256_HEX_CHARS], std::slice::Iter<'_, u8>)>();
    if structure >= digits {
        structure
    } else {
        digits
    }
};

pub(super) enum CurrentControlFailure<Admission> {
    Projection(ProjectionError),
    Admission(Admission),
    Digest(InputIdentityParseError),
    MissingCurrent,
}

impl<Admission: Into<DerivedError>> From<CurrentControlFailure<Admission>> for DerivedError {
    fn from(source: CurrentControlFailure<Admission>) -> Self {
        match source {
            CurrentControlFailure::Projection(source) => source.into(),
            CurrentControlFailure::Admission(source) => source.into(),
            CurrentControlFailure::Digest(source) => {
                super::super::stored_row::field_failure::identity(InputIdentitySourceError::from(
                    source,
                ))
            }
            CurrentControlFailure::MissingCurrent => Self::UnreportedSourceInspection,
        }
    }
}

type CurrentControlReply<Admission, T = EditionIdentity> =
    Result<ControlFlow<(), T>, CurrentControlFailure<Admission>>;

type CurrentKeyReply<Admission> =
    Option<CurrentControlReply<Admission, Option<[u8; EDITION_KEY_BYTES]>>>;
type CurrentOwnerReply<Admission> = CurrentControlReply<Admission, Option<bool>>;

enum StoredControlLookup<Failure, Current = EditionIdentity, Extended = ControlReferences> {
    Missing,
    KeyChanged,
    Current(Result<ControlFlow<(), Current>, Failure>),
    Extended(Result<ControlFlow<(), Extended>, DerivedError>),
}

/// Logical namespace eligibility and ownership of complete immutable production sources.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, WireModel, WireSource)]
#[serde(deny_unknown_fields)]
#[wire(view = NamespaceControlView)]
#[wire_source(error = NamespaceControlSourceError)]
pub(crate) struct NamespaceControl<State = NamespaceState> {
    /// Latest admitted complete production source, including an explicitly empty pending source.
    pub(crate) observed: EditionIdentity,
    /// Independently retained confirmed production; absent when no trusted baseline is available.
    pub(crate) confirmed: Option<EditionIdentity>,
    /// Sole authority for current support eligibility and its reconstructible exclusion cause.
    pub(crate) state: State,
}

impl StoredObjectModel<3> for NamespaceControl {
    const MEMBERS: [&'static str; 3] = ["confirmed", "observed", "state"];

    fn project_member<A: ResourceAdmission + ?Sized>(
        members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 3>,
        index: usize,
        mut emission: Option<(EmissionMode, &mut dyn EmissionSink)>,
    ) -> Result<Option<Projection>, ModelSourceError<A::Error, Self::Error, EmissionError>> {
        macro_rules! field_error {
            ($result:expr, $field:ident) => {
                $result.map_err(|source| {
                    source.map_domain(|source| {
                        ObjectModelError::Members(CollectionSourceError::Element {
                            index,
                            source: NamespaceControlSourceError::$field {
                                source: Box::new(ModelProjectionError::Domain { source }),
                            },
                        })
                    })
                })
            };
        }
        if index < 2 {
            let literal_emission = emission.as_mut().map(|(mode, sink)| {
                let sink: &mut dyn EmissionSink = &mut **sink;
                (*mode, sink)
            });
            if let Some(projected) =
                members.project_sha256_literal(index, index == 0, literal_emission)?
            {
                return Ok(Some(projected));
            }
        }
        match index {
            0 => field_error!(
                members.project_field::<Option<EditionIdentity>>(index, emission),
                Field1
            ),
            1 => field_error!(
                members.project_field::<EditionIdentity>(index, emission),
                Field0
            ),
            2 => field_error!(
                NamespaceState::project_stored_member(members, index, emission),
                Field2
            ),
            _ => Ok(None),
        }
    }
}

/// Fixed ownership facts without retained lifecycle or recipe metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ControlReferences {
    /// Both roles point to one verified current edition.
    Current(EditionIdentity),
    /// The observed candidate has no current eligibility.
    Pending {
        observed: EditionIdentity,
        confirmed: Option<EditionIdentity>,
    },
}

impl ControlReferences {
    pub(super) const fn observed(&self) -> EditionIdentity {
        match self {
            Self::Current(edition)
            | Self::Pending {
                observed: edition, ..
            } => *edition,
        }
    }

    pub(super) const fn confirmed(&self) -> Option<EditionIdentity> {
        match self {
            Self::Current(edition) => Some(*edition),
            Self::Pending { confirmed, .. } => *confirmed,
        }
    }

    pub(super) const fn current(&self) -> bool {
        matches!(self, Self::Current(_))
    }

    pub(super) const fn edition(&self, source: NamespaceSource) -> Option<&EditionIdentity> {
        match (self, source) {
            (Self::Current(edition), _)
            | (
                Self::Pending {
                    observed: edition, ..
                },
                NamespaceSource::Observed,
            ) => Some(edition),
            (Self::Pending { confirmed, .. }, NamespaceSource::Confirmed) => confirmed.as_ref(),
        }
    }

    pub(super) fn role_of(&self, edition: &[u8; NAMESPACE_KEY_LEN]) -> Option<NamespaceSource> {
        let owns = |role| {
            self.edition(role)
                .is_some_and(|known| known.digest() == edition)
        };
        [NamespaceSource::Observed, NamespaceSource::Confirmed]
            .into_iter()
            .find(|&role| owns(role))
    }

    pub(super) fn owns(&self, edition: EditionIdentity) -> bool {
        self.owns_digest(edition.digest())
    }

    pub(super) fn owns_digest(&self, digest: &[u8; super::super::keys::NAMESPACE_KEY_LEN]) -> bool {
        match self {
            Self::Current(edition) => edition.digest() == digest,
            Self::Pending {
                observed,
                confirmed,
            } => {
                observed.digest() == digest
                    || confirmed
                        .as_ref()
                        .is_some_and(|edition| edition.digest() == digest)
            }
        }
    }

    // The inactive edition payload does not hold an original source digest.
    fn unused_payload_bytes(&self) -> u64 {
        let retained = match self {
            Self::Current(_)
            | Self::Pending {
                confirmed: None, ..
            } => 1,
            Self::Pending {
                confirmed: Some(_), ..
            } => 2,
        };
        ((2 - retained) * size_of::<EditionIdentity>()) as u64
    }
}

/// Ownership facts charged through their consumer's complete residency.
#[derive(Debug)]
pub(super) struct ReservedControlReferences<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    references: ControlReferences,
    reservation: MemoryReservation<'memory, 'resources, A>,
}

impl<A: ResourceAdmission + ?Sized> ReservedControlReferences<'_, '_, A> {
    pub(super) const fn references(&self) -> &ControlReferences {
        &self.references
    }
}

impl<'memory, 'resources, A> ReservedControlReferences<'memory, 'resources, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    const CURRENT_BYTES: usize = size_of::<Self>() - size_of::<EditionIdentity>();

    pub(super) fn restore_reply_bytes() -> usize {
        let admission = size_of::<
            Result<
                ControlFlow<(), Result<MemoryReservation<'memory, 'resources, A>, A::Error>>,
                ProjectionError,
            >,
        >();
        let failure = size_of::<CurrentControlFailure<A::Error>>();
        let delivered =
            size_of::<CurrentControlReply<A::Error, Self>>().saturating_sub(Self::CURRENT_BYTES);
        admission.max(failure).max(delivered)
    }

    fn retirement_reply_bytes() -> usize {
        let transfer = size_of::<
            Result<
                ControlFlow<
                    (),
                    (
                        Result<(), A::Error>,
                        MemoryReservation<'memory, 'resources, A>,
                    ),
                >,
                ProjectionError,
            >,
        >();
        transfer.max(size_of::<CurrentControlFailure<A::Error>>())
    }

    pub(super) fn can_lend_restoration(
        &self,
        target: &MemoryReservation<'_, 'resources, A>,
        bytes: u64,
        vacant_reply: u64,
    ) -> bool {
        let original = self.reservation.retained_bytes();
        bytes == 0
            || (std::ptr::eq(self.reservation.workspace(), target.workspace())
            && target.workspace().admission().live_memory_admission_is_passive()
            && self.reservation.has_unregistered_debit()
            && target.has_unregistered_debit()
            && bytes <= original
            // The transfer reply occupies the retired control and the
            // still-empty production destination before row projection.
            && (Self::retirement_reply_bytes() as u64).saturating_sub(vacant_reply) <= original)
    }

    /// Releases the control and transfers only the reply storage required
    /// to restore it later. The original key is already supplied by Redb.
    pub(super) fn retire_for_restoration(
        self,
        target: &mut MemoryReservation<'_, 'resources, A>,
        bytes: u64,
        vacant_reply: u64,
    ) -> Result<ControlFlow<()>, CurrentControlFailure<A::Error>> {
        debug_assert!(self.can_lend_restoration(target, bytes, vacant_reply));
        if bytes == 0 {
            return Ok(ControlFlow::Continue(()));
        }
        let Self {
            references: _,
            reservation: mut custody,
        } = self;
        let moved = target.grow_from(&mut custody, bytes, bytes);
        let (moved, custody) =
            match precision_wire_model::projection_checkpoint_after((moved, custody)) {
                Ok(ControlFlow::Continue(transfer)) => transfer,
                Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
                Err(source) => return Err(CurrentControlFailure::Projection(source)),
            };
        drop(custody);
        moved.map_err(CurrentControlFailure::Admission)?;
        Ok(ControlFlow::Continue(()))
    }

    /// Restores the original current role from its proved production key.
    pub(super) fn restore_current(
        memory: &'memory ScopedMemory<'resources, A>,
        edition: &[u8; NAMESPACE_KEY_LEN],
    ) -> Result<ControlFlow<(), Self>, CurrentControlFailure<A::Error>> {
        let tentative = match precision_wire_model::projection_checkpoint_after(
            memory.reserve(Self::CURRENT_BYTES as u64),
        ) {
            Ok(ControlFlow::Continue(tentative)) => tentative,
            Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
            Err(source) => return Err(CurrentControlFailure::Projection(source)),
        };
        let reservation = tentative.map_err(CurrentControlFailure::Admission)?;
        Ok(ControlFlow::Continue(Self {
            references: ControlReferences::Current(EditionIdentity::new(
                InputIdentity::from_digest(*edition),
            )),
            reservation,
        }))
    }

    fn key_admission_bytes() -> u64 {
        let resident = size_of::<(EditionIdentity, MemoryReservation<'memory, 'resources, A>)>();
        let attempted = size_of::<Result<ControlFlow<(), Result<(), A::Error>>, ProjectionError>>();
        let selected = size_of::<CurrentControlReply<A::Error, ()>>();
        (resident + attempted.max(selected)) as u64
    }

    pub(super) fn can_prepare_key(&self) -> bool {
        self.references.current()
            && self.reservation.retained_bytes() >= Self::key_admission_bytes()
    }

    /// Moves a current control into the single key of a borrowed point read.
    pub(super) fn into_production_key(
        self,
        namespace: &[u8; NAMESPACE_KEY_LEN],
    ) -> CurrentControlReply<A::Error, ReservedCurrentProductionKey<'memory, 'resources, A>> {
        debug_assert!(self.can_prepare_key());
        let Self {
            references,
            mut reservation,
        } = self;
        let ControlReferences::Current(edition) = references else {
            return Err(CurrentControlFailure::MissingCurrent);
        };
        let carrying = size_of::<ReservedCurrentProductionKey<'memory, 'resources, A>>();
        let receiving = size_of::<
            CurrentControlReply<A::Error, ReservedCurrentProductionKey<'memory, 'resources, A>>,
        >();
        let building = carrying + size_of::<EditionIdentity>();
        let workspace = (building.max(receiving) as u64).max(Self::key_admission_bytes());
        let additional = workspace.saturating_sub(reservation.retained_bytes());
        match precision_wire_model::projection_checkpoint_after(reservation.grow(additional)) {
            Ok(ControlFlow::Continue(grown)) => grown.map_err(CurrentControlFailure::Admission)?,
            Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
            Err(source) => return Err(CurrentControlFailure::Projection(source)),
        }
        let key = [*namespace, *edition.digest()];
        let released =
            reservation.shrink(reservation.retained_bytes() - receiving.max(carrying) as u64);
        debug_assert!(released);
        Ok(ControlFlow::Continue(ReservedCurrentProductionKey {
            key,
            reservation,
        }))
    }
}

/// Exact synthesized key that retains the original current control's debit.
pub(super) struct ReservedCurrentProductionKey<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    key: [[u8; NAMESPACE_KEY_LEN]; 2],
    reservation: MemoryReservation<'memory, 'resources, A>,
}

impl<'memory, 'resources, A> ReservedCurrentProductionKey<'memory, 'resources, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    pub(super) fn key(&mut self) -> &[u8] {
        let retained = size_of::<Self>() as u64;
        let released = self
            .reservation
            .shrink(self.reservation.retained_bytes() - retained);
        debug_assert!(released);
        self.key.as_flattened()
    }

    pub(super) fn into_control(self) -> ReservedControlReferences<'memory, 'resources, A> {
        let Self {
            key: [_, edition],
            mut reservation,
        } = self;
        let references =
            ControlReferences::Current(EditionIdentity::new(InputIdentity::from_digest(edition)));
        let released = reservation.shrink(
            reservation.retained_bytes() - ReservedControlReferences::<A>::CURRENT_BYTES as u64,
        );
        debug_assert!(released);
        ReservedControlReferences {
            references,
            reservation,
        }
    }
}

/// Exact production lookup key proved by the current role in the original reply.
pub(super) struct CurrentProductionKey<'reply> {
    key: [u8; EDITION_KEY_BYTES],
    _reply: std::marker::PhantomData<&'reply ()>,
}

impl CurrentProductionKey<'_> {
    pub(super) const fn key(&self) -> &[u8; EDITION_KEY_BYTES] {
        &self.key
    }
}

impl NamespaceControl {
    /// Resolves the canonical current control using its caller's vacant reply.
    /// Other spellings stay with the ordinary owned control reader.
    pub(super) fn current_production_key_in<'reply, A>(
        reader: &(impl StoreRead + ?Sized),
        tables: &FamilyTables,
        namespace: &[u8; NAMESPACE_KEY_LEN],
        reply: &'reply MemoryReservation<'_, '_, A>,
        vacant: usize,
    ) -> Result<ControlFlow<(), Option<CurrentProductionKey<'reply>>>, JournalError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        let Some(snapshot) = reader.snapshot_values() else {
            return Ok(ControlFlow::Continue(None));
        };
        let memory = reply.workspace();
        if !memory.admission().live_memory_admission_is_passive()
            || !memory.admission().local_source_checkpoint_is_inert()
        {
            return Ok(ControlFlow::Continue(None));
        }
        let checked = size_of::<&[u8; SHA256_HEX_CHARS]>()
            + size_of::<Result<ControlFlow<()>, ProjectionError>>();
        let receiving = size_of::<CurrentKeyReply<A::Error>>();
        if vacant as u64 > reply.retained_bytes() {
            return Err(DerivedError::UnreportedSourceInspection.into());
        }
        if receiving > vacant {
            return Ok(ControlFlow::Continue(None));
        }
        let mut received: CurrentKeyReply<A::Error> = None;
        let mut project = |bytes: &[u8]| {
            received = Some((|| {
                let Some(digest) = canonical_current_digest(bytes) else {
                    return Ok(ControlFlow::Continue(None));
                };
                // Each original digest checkpoint has a projection guard
                // before and after the inert local source check.
                for _ in 0..2 {
                    if inert_current_checkpoint()
                        .map_err(CurrentControlFailure::Projection)?
                        .is_break()
                    {
                        return Ok(ControlFlow::Break(()));
                    }
                }
                let mut key = [0; EDITION_KEY_BYTES];
                let (original, edition) = key.split_at_mut(NAMESPACE_KEY_LEN);
                original.copy_from_slice(namespace);
                base16ct::lower::decode(digest, edition).map_err(|_| {
                    CurrentControlFailure::Digest(InputIdentityParseError::NotLowercaseHexadecimal)
                })?;
                Ok(ControlFlow::Continue(Some(key)))
            })());
        };
        let resident = size_of::<MemoryReservation<'_, '_, A>>()
            + size_of::<&dyn precision_store::SnapshotValues>()
            + size_of_val(&project)
            + size_of::<TableName<'_>>();
        let lookup = size_of::<Result<(), StoreError>>();
        let decoding = EDITION_KEY_BYTES
            + size_of::<&[u8; SHA256_HEX_CHARS]>()
            + size_of::<(&mut [u8], &mut [u8])>().max(size_of::<Result<&[u8], base16ct::Error>>());
        // The receiving slot is vacant through both current-digest checkpoints.
        // The original callback and snapshot remain live until they return.
        let working = resident + lookup.max(checked).max(decoding).max(receiving);
        let frame = memory.reserve(working.saturating_sub(vacant) as u64);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let Ok(frame) = frame else {
            // This optional passive probe cannot take ownership of the
            // ordinary control reader's admission or source refusal.
            return Ok(ControlFlow::Continue(None));
        };
        snapshot.visit_value(tables.namespaces()?, namespace, &mut project)?;
        let selected = received
            .ok_or_else(|| DerivedError::RouteWithoutHeader {
                namespace: namespace_from_digest(namespace),
            })?
            .map_err(DerivedError::from)?;
        let ControlFlow::Continue(key) = selected else {
            return Ok(ControlFlow::Break(()));
        };
        drop(frame);
        let Some(key) = key else {
            return Ok(ControlFlow::Continue(None));
        };
        Ok(crate::derived::projection_entry()?.map_continue(|()| {
            Some(CurrentProductionKey {
                key,
                _reply: std::marker::PhantomData,
            })
        }))
    }

    /// Checks an original edition against an exact current control without
    /// constructing a new digest. Other shapes still need the complete model.
    pub(super) fn current_owns_original<A>(
        reader: &(impl StoreRead + ?Sized),
        tables: &FamilyTables,
        namespace: &[u8; NAMESPACE_KEY_LEN],
        original: &[u8; SHA256_HEX_CHARS / 2],
        memory: &ScopedMemory<'_, A>,
    ) -> Result<ControlFlow<(), Option<bool>>, JournalError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        let Some(snapshot) = reader.snapshot_values() else {
            return Ok(ControlFlow::Continue(None));
        };
        let inert = memory.admission().local_source_checkpoint_is_inert();
        let mut received = None;
        let mut project = |bytes: &[u8]| {
            received = Some(match canonical_current_digest(bytes) {
                Some(digest) if memory.admission().local_source_checkpoint_is_inert() => {
                    let checked =
                        || inert_current_checkpoint().map_err(CurrentControlFailure::Projection);
                    (|| {
                        if checked()?.is_break() {
                            return Ok(ControlFlow::Break(()));
                        }
                        let matches = InputIdentity::matches_hexadecimal_digest(digest, original);
                        Ok(checked()?.map_continue(|()| Some(matches)))
                    })()
                }
                Some(digest) => inspect_current_digest(memory, || {
                    Ok(Some(InputIdentity::matches_hexadecimal_digest(
                        digest, original,
                    )))
                }),
                None => Ok(ControlFlow::Continue(None)),
            });
        };
        let reception = size_of::<Option<CurrentOwnerReply<A::Error>>>();
        let projection = size_of::<Result<ControlFlow<()>, ProjectionError>>();
        let checkpoint = if inert {
            projection
        } else {
            projection + size_of::<Option<Result<(), A::Error>>>()
        };
        let inspect = size_of::<(&[u8; SHA256_HEX_CHARS], &[u8; SHA256_HEX_CHARS / 2])>();
        let local = (inspect + checkpoint + size_of::<Option<bool>>())
            .max(inspect + InputIdentity::hexadecimal_comparison_workspace());
        let bytes = (size_of::<MemoryReservation<'_, '_, A>>()
            + size_of::<&dyn precision_store::SnapshotValues>()
            + size_of_val(&project)
            + reception
                .max(local)
                .max(size_of::<Result<(), StoreError>>())) as u64;
        let frame = memory.reserve(bytes);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let frame = frame.map_err(Into::<DerivedError>::into)?;
        snapshot.visit_value(tables.namespaces()?, namespace, &mut project)?;
        let verified = match received {
            Some(Ok(verified)) => Some(verified),
            Some(Err(source)) => return Err(DerivedError::from(source).into()),
            None => None,
        };
        drop(frame);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        verified.ok_or_else(|| {
            DerivedError::RouteWithoutHeader {
                namespace: namespace_from_digest(namespace),
            }
            .into()
        })
    }

    /// Reads just the original edition's logical role on the census request.
    ///
    /// # Errors
    /// Original admission, control, key, projection or provider refusal.
    pub(super) fn read_original_role_in<A>(
        reader: &(impl StoreRead + ?Sized),
        tables: &FamilyTables,
        (namespace, edition): (&[u8; NAMESPACE_KEY_LEN], &[u8; NAMESPACE_KEY_LEN]),
        handoff: &mut MemoryReservation<'_, '_, A>,
    ) -> Result<ControlFlow<(), Option<NamespaceSource>>, JournalError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        type Reply =
            StoredControlLookup<ProjectionError, Option<NamespaceSource>, Option<NamespaceSource>>;
        type Current = Result<ControlFlow<(), Option<NamespaceSource>>, ProjectionError>;
        let memory = handoff.workspace();
        let baseline = handoff.retained_bytes();
        let (starting, extended) = Self::original_role_bytes::<A, Reply, Current>(baseline)?;
        let mut held = baseline;
        let role = (|| {
            if extend_stored_control(handoff, &mut held, starting)
                .map_err(DerivedError::from)?
                .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            let selected = |digest: &[u8; SHA256_HEX_CHARS]| -> Current {
                if inert_current_checkpoint()?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                let owns = InputIdentity::matches_hexadecimal_digest(digest, edition);
                Ok(inert_current_checkpoint()?
                    .map_continue(|()| owns.then_some(NamespaceSource::Observed)))
            };
            let mut reply = Reply::Missing;
            let visited = reader.visit(tables.namespaces()?, namespace, &mut |key, bytes| {
                reply = if key != namespace {
                    Reply::KeyChanged
                } else if let Some(digest) = canonical_current_digest(bytes) {
                    Reply::Current(selected(digest))
                } else {
                    Reply::Extended(
                        extend_stored_control(handoff, &mut held, extended)
                            .map_err(DerivedError::from)
                            .and_then(|flow| {
                                if flow.is_break() {
                                    return Ok(ControlFlow::Break(()));
                                }
                                Self::project_references(
                                    bytes,
                                    memory,
                                    Some((namespace, tables.generation())),
                                )
                                .map(|flow| {
                                    flow.map_continue(|references| references.role_of(edition))
                                })
                            }),
                    )
                };
                if matches!(
                    &reply,
                    Reply::Current(Ok(ControlFlow::Continue(_)))
                        | Reply::Extended(Ok(ControlFlow::Continue(_)))
                ) {
                    ControlFlow::Continue(())
                } else {
                    ControlFlow::Break(())
                }
            });
            let selected = match reply {
                Reply::Current(result) => result.map_err(DerivedError::from)?,
                Reply::Extended(result) => result?,
                Reply::KeyChanged => {
                    return Err(row_failure(ControlReadError::Key {
                        namespace: namespace_from_digest(namespace),
                    })
                    .into());
                }
                Reply::Missing => {
                    visited?;
                    return Err(DerivedError::RouteWithoutHeader {
                        namespace: namespace_from_digest(namespace),
                    }
                    .into());
                }
            };
            let ControlFlow::Continue(role) = selected else {
                return Ok(ControlFlow::Break(()));
            };
            visited?;
            Ok(crate::derived::projection_entry()?.map_continue(|()| role))
        })();
        let retired = handoff.shrink(held - baseline);
        debug_assert!(retired);
        role
    }

    fn original_role_bytes<A: ResourceAdmission + ?Sized, Reply, Current>(
        baseline: u64,
    ) -> Result<(u64, u64), DerivedError> {
        type Checkpoint = Result<ControlFlow<()>, ProjectionError>;
        let backend = size_of::<Result<VisitOutcome, StoreError>>();
        let resident = size_of::<(
            &[u8; NAMESPACE_KEY_LEN],
            &[u8; NAMESPACE_KEY_LEN],
            &mut MemoryReservation<'_, '_, A>,
        )>();
        let compare = size_of::<(&[u8; SHA256_HEX_CHARS], &[u8; NAMESPACE_KEY_LEN])>()
            + InputIdentity::hexadecimal_comparison_workspace();
        let checking =
            size_of::<(&[u8; SHA256_HEX_CHARS], Checkpoint)>().max(size_of::<(bool, Checkpoint)>());
        let receiving = size_of::<Option<Current>>() + backend;
        let starting = precision_wire_model::checked_workspace_size(
            baseline,
            &[
                resident,
                CURRENT_CONTROL_SYNTAX
                    .max(compare)
                    .max(checking)
                    .max(receiving),
            ],
        )
        .map_err(DerivedError::from)?;
        let extended = precision_wire_model::checked_workspace_size(
            baseline,
            &[
                resident,
                backend,
                size_of::<Reply>().max(size_of::<
                    Result<ControlFlow<(), ControlReferences>, DerivedError>,
                >()),
            ],
        )
        .map_err(DerivedError::from)?;
        Ok((starting, extended))
    }

    /// Reads exact logical ownership without retaining the control's lifecycle metadata.
    ///
    /// # Errors
    /// Original control key, source, cumulative admission or backend refusal.
    pub(super) fn read_stored<'memory, 'resources, A>(
        reader: &(impl StoreRead + ?Sized),
        tables: &FamilyTables,
        namespace: &NamespaceId,
        memory: &'memory ScopedMemory<'resources, A>,
    ) -> Result<ControlFlow<(), ReservedControlReferences<'memory, 'resources, A>>, JournalError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        Self::read_stored_digest(reader, tables, namespace.identity_ref().digest(), memory)
    }

    pub(super) fn read_stored_digest<'memory, 'resources, A>(
        reader: &(impl StoreRead + ?Sized),
        tables: &FamilyTables,
        namespace: &[u8; NAMESPACE_KEY_LEN],
        memory: &'memory ScopedMemory<'resources, A>,
    ) -> Result<ControlFlow<(), ReservedControlReferences<'memory, 'resources, A>>, JournalError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        Self::require_stored_digest(reader, tables, namespace, memory, false)
    }

    /// Reads the role for a point lookup that may synthesize its original key.
    pub(super) fn read_stored_for_point<'memory, 'resources, A>(
        reader: &(impl StoreRead + ?Sized),
        tables: &FamilyTables,
        namespace: &NamespaceId,
        memory: &'memory ScopedMemory<'resources, A>,
    ) -> Result<ControlFlow<(), ReservedControlReferences<'memory, 'resources, A>>, JournalError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        let keep_key_workspace = memory.admission().live_memory_admission_is_passive()
            && memory.admission().local_source_checkpoint_is_inert()
            && reader.snapshot_values().is_none();
        Self::require_stored_digest(
            reader,
            tables,
            namespace.identity_ref().digest(),
            memory,
            keep_key_workspace,
        )
    }

    fn require_stored_digest<'memory, 'resources, A>(
        reader: &(impl StoreRead + ?Sized),
        tables: &FamilyTables,
        namespace: &[u8; NAMESPACE_KEY_LEN],
        memory: &'memory ScopedMemory<'resources, A>,
        keep_key_workspace: bool,
    ) -> Result<ControlFlow<(), ReservedControlReferences<'memory, 'resources, A>>, JournalError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        match Self::find_stored_digest(reader, tables, namespace, memory, keep_key_workspace)? {
            ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
            ControlFlow::Continue(control) => control.map(ControlFlow::Continue).ok_or_else(|| {
                DerivedError::RouteWithoutHeader {
                    namespace: namespace_from_digest(namespace),
                }
                .into()
            }),
        }
    }

    /// Reads an existing logical control, distinguishing absence from invalid ownership.
    ///
    /// # Errors
    /// Original key, source, admission or backend refusal.
    pub(super) fn find_stored<'memory, 'resources, A>(
        reader: &(impl StoreRead + ?Sized),
        tables: &FamilyTables,
        namespace: &NamespaceId,
        memory: &'memory ScopedMemory<'resources, A>,
    ) -> Result<
        ControlFlow<(), Option<ReservedControlReferences<'memory, 'resources, A>>>,
        JournalError,
    >
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        Self::find_stored_digest(
            reader,
            tables,
            namespace.identity_ref().digest(),
            memory,
            false,
        )
    }

    fn find_stored_digest<'memory, 'resources, A>(
        reader: &(impl StoreRead + ?Sized),
        tables: &FamilyTables,
        namespace: &[u8; NAMESPACE_KEY_LEN],
        memory: &'memory ScopedMemory<'resources, A>,
        keep_key_workspace: bool,
    ) -> Result<
        ControlFlow<(), Option<ReservedControlReferences<'memory, 'resources, A>>>,
        JournalError,
    >
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        let result_bytes = size_of::<ReservedControlReferences<'_, '_, A>>() as u64;
        let snapshot = reader.snapshot_values();
        let (mut handoff_bytes, extended_bytes) = Self::digest_lookup_bytes::<A>(
            result_bytes,
            snapshot.as_ref().map(|_| size_of_val(&snapshot)),
        );
        let handoff = memory.reserve(handoff_bytes);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let mut handoff = handoff.map_err(Into::<DerivedError>::into)?;
        let mut control = StoredControlLookup::Missing;
        let table = tables.namespaces()?;
        let mut project = |key: Option<&[u8]>, bytes: &[u8]| {
            control = if key.is_some_and(|key| key != namespace) {
                StoredControlLookup::KeyChanged
            } else if let Some(digest) = canonical_current_digest(bytes) {
                StoredControlLookup::Current(project_current_digest(digest, memory))
            } else {
                let prepared =
                    extend_stored_control(&mut handoff, &mut handoff_bytes, extended_bytes);
                match prepared {
                    Ok(ControlFlow::Continue(())) => {
                        StoredControlLookup::Extended(Self::project_references(
                            bytes,
                            memory,
                            Some((namespace, tables.generation())),
                        ))
                    }
                    Ok(ControlFlow::Break(())) => {
                        StoredControlLookup::Current(Ok(ControlFlow::Break(())))
                    }
                    Err(source) => StoredControlLookup::Current(Err(source)),
                }
            };
            if matches!(
                &control,
                StoredControlLookup::Current(Ok(ControlFlow::Continue(_)))
                    | StoredControlLookup::Extended(Ok(ControlFlow::Continue(_)))
            ) {
                ControlFlow::Continue(())
            } else {
                ControlFlow::Break(())
            }
        };
        let visited = if let Some(snapshot) = snapshot {
            snapshot.visit_value(table, namespace, &mut |bytes| {
                let _ = project(None, bytes);
            })
        } else {
            reader
                .visit(table, namespace, &mut |key, bytes| {
                    project(Some(key), bytes)
                })
                .map(|_| ())
        };
        let selected = match control {
            StoredControlLookup::Current(Ok(result)) => {
                result.map_continue(ControlReferences::Current)
            }
            StoredControlLookup::Current(Err(source)) => {
                drop(visited);
                return Err(DerivedError::from(source).into());
            }
            StoredControlLookup::Extended(Ok(result)) => result,
            StoredControlLookup::Extended(Err(source)) => {
                drop(visited);
                return Err(source.into());
            }
            StoredControlLookup::KeyChanged => {
                drop(visited);
                return Err(row_failure(ControlReadError::Key {
                    namespace: namespace_from_digest(namespace),
                })
                .into());
            }
            StoredControlLookup::Missing => {
                visited?;
                return Ok(ControlFlow::Continue(None));
            }
        };
        let ControlFlow::Continue(references) = selected else {
            return Ok(ControlFlow::Break(()));
        };
        visited?;
        let phase = ReservedControlReferences::<A>::key_admission_bytes();
        let mut retained = result_bytes - references.unused_payload_bytes();
        if keep_key_workspace && references.current() && phase <= handoff_bytes {
            retained = retained.max(phase);
        }
        let released = handoff.shrink(handoff_bytes - retained);
        debug_assert!(released);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(Some(ReservedControlReferences {
            references,
            reservation: handoff,
        })))
    }

    fn digest_lookup_bytes<A: ResourceAdmission + ?Sized>(
        result_bytes: u64,
        snapshot_bytes: Option<usize>,
    ) -> (u64, u64) {
        let custody = size_of::<MemoryReservation<'_, '_, A>>();
        let (lookup, overlapping_backend, exact_captures) = if let Some(captures) = snapshot_bytes {
            (size_of::<Result<(), StoreError>>(), 0, captures)
        } else {
            (0, size_of::<Result<VisitOutcome, StoreError>>(), 0)
        };
        let current_reply =
            size_of::<Option<CurrentControlReply<A::Error>>>() + overlapping_backend;
        let raw_checkpoint = stored_hash_checkpoint_reply_bytes::<A>();
        let selected_checkpoint =
            size_of::<Result<ControlFlow<()>, CurrentControlFailure<A::Error>>>();
        let checkpoint =
            size_of::<&[u8; SHA256_HEX_CHARS]>() + raw_checkpoint.max(selected_checkpoint);
        let current_workspace = CURRENT_DIGEST_WORKSPACE
            .max(checkpoint)
            .max(current_reply)
            .max(lookup);
        let current_result_bytes = result_bytes - size_of::<EditionIdentity>() as u64;
        let handoff_bytes =
            current_result_bytes.max((custody + exact_captures + current_workspace) as u64);
        let extended_bytes = result_bytes.max(
            (custody
                + exact_captures
                + size_of::<StoredControlLookup<CurrentControlFailure<A::Error>>>()
                + overlapping_backend) as u64,
        );
        (handoff_bytes, extended_bytes)
    }

    /// Validates the original control inside an admitted, empty row reply.
    pub(super) fn validate_source_in<A>(
        bytes: &[u8],
        row_reply: &mut MemoryReservation<'_, '_, A>,
    ) -> Result<ControlFlow<()>, DerivedError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        let memory = row_reply.workspace();
        let checkpoint = size_of::<Option<Result<(), A::Error>>>()
            + size_of::<CurrentControlReply<A::Error, ()>>();
        let returned = size_of::<Result<ControlFlow<(), bool>, DerivedError>>();
        let setup = size_of::<Result<(), A::Error>>()
            + size_of::<Result<ControlFlow<()>, ProjectionError>>();
        let bytes_needed = (CURRENT_CONTROL_SYNTAX
            .max(checkpoint)
            .max(returned)
            .max(setup)
            + size_of::<(&[u8], &mut MemoryReservation<'_, '_, A>)>())
            as u64;
        let reply_bytes = super::super::traversal::borrowed_prefix_reply_bytes::<()>() as u64;
        debug_assert!(row_reply.retained_bytes() >= reply_bytes);
        if precision_wire_model::projection_checkpoint()
            .map_err(DerivedError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let account = memory.admission();
        let simple = CURRENT_CONTROL_SYNTAX
            .max(size_of::<Result<ControlFlow<()>, ProjectionError>>())
            + size_of::<(&[u8], &mut MemoryReservation<'_, '_, A>)>();
        if simple as u64 <= reply_bytes
            && account.live_memory_admission_is_passive()
            && account.local_source_checkpoint_is_inert()
        {
            if precision_wire_model::projection_checkpoint()
                .map_err(DerivedError::from)?
                .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            if canonical_current_digest(bytes).is_none() {
                return Self::read_source(bytes, memory).map(|flow| flow.map_continue(drop));
            }
            // A proved literal still crosses both projection boundaries
            // of each source checkpoint.
            if inert_current_checkpoint()
                .map_err(DerivedError::from)?
                .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            return inert_current_checkpoint().map_err(DerivedError::from);
        }
        let uncovered = bytes_needed.saturating_sub(reply_bytes);
        let admitted = row_reply.grow(uncovered);
        let acquired = admitted.is_ok();
        let checked = (|| {
            if precision_wire_model::projection_checkpoint()
                .map_err(DerivedError::from)?
                .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            admitted.map_err(Into::<DerivedError>::into)?;
            if canonical_current_digest(bytes).is_none() {
                return Ok(ControlFlow::Continue(false));
            }
            inspect_current_digest(memory, || Ok(()))
                .map(|flow| flow.map_continue(|()| true))
                .map_err(DerivedError::from)
        })();
        if acquired {
            let released = row_reply.shrink(uncovered);
            debug_assert!(released);
        }
        match checked? {
            ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
            ControlFlow::Continue(true) => Ok(ControlFlow::Continue(())),
            ControlFlow::Continue(false) => {
                Self::read_source(bytes, memory).map(|flow| flow.map_continue(drop))
            }
        }
    }

    /// Retains role references and eligibility after validating the complete bounded control source.
    ///
    /// # Errors
    /// Original canonical source, lifecycle validation or cumulative admission refusal.
    pub(super) fn read_source<'memory, 'resources, A>(
        bytes: &[u8],
        memory: &'memory ScopedMemory<'resources, A>,
    ) -> Result<ControlFlow<(), ReservedControlReferences<'memory, 'resources, A>>, DerivedError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        if precision_wire_model::projection_checkpoint()
            .map_err(DerivedError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let mut reservation = memory
            .reserve(size_of::<ReservedControlReferences<'_, '_, A>>() as u64)
            .map_err(Into::into)?;
        Ok(
            Self::project_references(bytes, memory, None)?.map_continue(|references| {
                let released = reservation.shrink(references.unused_payload_bytes());
                debug_assert!(released);
                ReservedControlReferences {
                    references,
                    reservation,
                }
            }),
        )
    }

    fn project_references<A>(
        bytes: &[u8],
        memory: &ScopedMemory<'_, A>,
        owner: Option<(&[u8; NAMESPACE_KEY_LEN], FamilyGeneration)>,
    ) -> Result<ControlFlow<(), ControlReferences>, DerivedError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        if precision_wire_model::projection_checkpoint()
            .map_err(DerivedError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        if let Some(digest) = canonical_current_digest(bytes) {
            if stored_hash_checkpoint(memory)?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            let scratch = memory.reserve(CURRENT_DIGEST_WORKSPACE as u64);
            if precision_wire_model::projection_checkpoint()
                .map_err(DerivedError::from)?
                .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            let _scratch = scratch.map_err(Into::<DerivedError>::into)?;
            let identity = decode_current_digest(digest)
                .map_err(InputIdentitySourceError::from)
                .map_err(super::super::stored_row::field_failure::identity)?;
            if stored_hash_checkpoint(memory)?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            return Ok(ControlFlow::Continue(ControlReferences::Current(identity)));
        }
        let ControlFlow::Continue(row) = open_control_row(
            || open_stored_object::<Self, A, 3>(bytes, EmissionMode::Record, memory),
            owner,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let ControlFlow::Continue(members) = row
            .member_values(&Self::MEMBERS)
            .map_err(replay_source_failure)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let members = members.ok_or_else(|| row_failure(ControlProjectionError::NotObject))?;
        let temporary = memory
            .reserve(CONTROL_PROJECTION_BYTES)
            .map_err(Into::<DerivedError>::into)?;
        let observed = required(members.get(1), "observed")?.bytes();
        let confirmed = required(members.get(0), "confirmed")?.bytes();
        let state = required(members.get(2), "state")?.bytes();
        drop(members);
        let observed = proved_edition(observed, "observed")?;
        let confirmed = if confirmed == b"null" {
            None
        } else {
            Some(proved_edition(confirmed, "confirmed")?)
        };
        if stored_hash_checkpoint(memory)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let references = if state == NamespaceState::CURRENT_STORED {
            let confirmed = confirmed
                .ok_or_else(|| row_failure(ControlProjectionError::CurrentWithoutConfirmed))?;
            if confirmed != observed {
                return Err(row_failure(
                    ControlProjectionError::CurrentWithHistoricalBaseline {
                        observed,
                        confirmed,
                    },
                ));
            }
            ControlReferences::Current(observed)
        } else {
            ControlReferences::Pending {
                observed,
                confirmed,
            }
        };
        drop(temporary);
        Ok(ControlFlow::Continue(references))
    }
}

/// Proves the complete record spelling and shared role identity of a current
/// control. All other shapes use the full stored model and its typed refusals.
fn extend_stored_control<A: ResourceAdmission + ?Sized>(
    handoff: &mut MemoryReservation<'_, '_, A>,
    handoff_bytes: &mut u64,
    extended_bytes: u64,
) -> CurrentControlReply<A::Error, ()> {
    let checkpoint =
        || precision_wire_model::projection_checkpoint().map_err(CurrentControlFailure::Projection);
    if checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let offered = extended_bytes.max(*handoff_bytes);
    let admitted = handoff.grow(offered - *handoff_bytes);
    if admitted.is_ok() {
        *handoff_bytes = offered;
    }
    if checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    admitted.map_err(CurrentControlFailure::Admission)?;
    Ok(ControlFlow::Continue(()))
}

fn project_current_digest<A>(
    digest: &[u8; SHA256_HEX_CHARS],
    memory: &ScopedMemory<'_, A>,
) -> CurrentControlReply<A::Error>
where
    A: ResourceAdmission + ?Sized,
{
    // The complete spelling check already proved this digest canonical.
    // Keep its original borrow through both checkpoints before decoding it.
    let ControlFlow::Continue(digest) = inspect_current_digest(memory, || Ok(digest))? else {
        return Ok(ControlFlow::Break(()));
    };
    decode_current_digest(digest)
        .map(ControlFlow::Continue)
        .map_err(CurrentControlFailure::Digest)
}

/// The immutable provider has no local state or failure between the guards.
fn inert_current_checkpoint() -> Result<ControlFlow<()>, ProjectionError> {
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    precision_wire_model::projection_checkpoint()
}

fn inspect_current_digest<A, T>(
    memory: &ScopedMemory<'_, A>,
    inspect: impl FnOnce() -> Result<T, CurrentControlFailure<A::Error>>,
) -> CurrentControlReply<A::Error, T>
where
    A: ResourceAdmission + ?Sized,
{
    let checkpoint = || {
        stored_hash_checkpoint_with(
            memory,
            CurrentControlFailure::Projection,
            CurrentControlFailure::Admission,
        )
    };
    if checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let inspected = inspect()?;
    Ok(checkpoint()?.map_continue(|()| inspected))
}

fn decode_current_digest(
    digest: &[u8; SHA256_HEX_CHARS],
) -> Result<EditionIdentity, InputIdentityParseError> {
    let mut decoded = [0; SHA256_HEX_CHARS / 2];
    base16ct::lower::decode(digest, &mut decoded)
        .map_err(|_| InputIdentityParseError::NotLowercaseHexadecimal)?;
    Ok(EditionIdentity::new(InputIdentity::from_digest(decoded)))
}

fn canonical_current_digest(bytes: &[u8]) -> Option<&[u8; SHA256_HEX_CHARS]> {
    let observed = {
        let fields = bytes.strip_prefix(br#"{"confirmed":""#)?;
        let (confirmed, fields) = fields.split_first_chunk::<SHA256_HEX_CHARS>()?;
        let fields = fields.strip_prefix(br#"","observed":""#)?;
        let (observed, fields) = fields.split_first_chunk::<SHA256_HEX_CHARS>()?;
        let state = fields.strip_prefix(br#"","state":"#)?.strip_suffix(b"}")?;
        if state != NamespaceState::CURRENT_STORED || confirmed != observed {
            return None;
        }
        observed
    };
    observed
        .iter()
        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(byte))
        .then_some(observed)
}

fn proved_edition(bytes: &[u8], field: &'static str) -> Result<EditionIdentity, DerivedError> {
    let Some(digest) = bytes
        .strip_prefix(b"\"")
        .and_then(|text| text.strip_suffix(b"\""))
    else {
        return Err(row_failure(ControlProjectionError::IdentityNotText {
            field,
        }));
    };
    let text = std::str::from_utf8(digest)
        .map_err(InputIdentitySourceError::from)
        .map_err(super::super::stored_row::field_failure::identity)?;
    text.parse()
        .map(EditionIdentity::new)
        .map_err(InputIdentitySourceError::from)
        .map_err(super::super::stored_row::field_failure::identity)
}

fn required<T>(value: Option<T>, field: &'static str) -> Result<T, DerivedError> {
    value.ok_or_else(|| row_failure(ControlProjectionError::Missing { field }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PendingCause;
    use precision_claims::NamespaceId;
    use precision_project_format::encode_record;
    use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

    use crate::derived::tests::support::RecordingAdmission;

    #[test]
    fn a_stored_current_control_reuses_its_original_result_grant() {
        use crate::derived::storage::editions::tests::item_fixture::item_fixture;
        use precision_store::{Store, StoreWriter};

        let fixture = item_fixture();
        let control = NamespaceControl {
            observed: fixture.source.edition,
            confirmed: Some(fixture.source.edition),
            state: NamespaceState::Current,
        };
        let mut writer = fixture.store.write().unwrap();
        writer
            .put(
                fixture.tables.namespaces().unwrap(),
                fixture.source.namespace.identity_ref().digest(),
                &encode_record(&control).unwrap(),
            )
            .unwrap();
        writer.commit().unwrap();
        let reader = fixture.store.read().unwrap();
        let sibling_bytes = size_of::<u64>() as u64;
        let result_bytes = size_of::<ReservedControlReferences<'_, '_, ResourceBounds>>() as u64;
        let retained_control_bytes = result_bytes - size_of::<EditionIdentity>() as u64;
        let bounds = ResourceBounds::builder()
            .pass_memory_bytes(sibling_bytes + result_bytes + CURRENT_DIGEST_WORKSPACE as u64 - 1)
            .build();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(sibling_bytes).unwrap();
        let ControlFlow::Continue(references) = NamespaceControl::read_stored(
            &reader,
            &fixture.tables,
            &fixture.source.namespace,
            &memory,
        )
        .unwrap() else {
            panic!("stored control stopped");
        };
        assert_eq!(
            references.references(),
            &ControlReferences::Current(fixture.source.edition)
        );
        assert_eq!(
            memory.retained_bytes(),
            sibling_bytes + retained_control_bytes
        );
        drop(references);
        assert_eq!(memory.retained_bytes(), sibling_bytes);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn current_control_proves_the_exact_physical_key_in_its_pending_reply() {
        use super::super::tests::resolved_fixture::fixture;
        use precision_store::Store;

        for current in [true, false] {
            let fixture = fixture(0, current);
            let reader = fixture.store.read().unwrap();
            let bounds = ResourceBounds::default();
            let memory = ScopedMemory::new(&bounds);
            let vacant = size_of::<
                Result<ControlFlow<(), Result<(u64, u64), JournalError>>, JournalError>,
            >();
            let reply = memory.reserve(vacant as u64).unwrap();
            let ControlFlow::Continue(proved) = NamespaceControl::current_production_key_in(
                &reader,
                &fixture.tables,
                fixture.observed.namespace.identity_ref().digest(),
                &reply,
                vacant,
            )
            .unwrap() else {
                panic!("unexpected control stop")
            };
            assert_eq!(
                proved.as_ref().map(CurrentProductionKey::key),
                current.then(|| fixture.observed.key()).as_ref()
            );
            assert_eq!(memory.retained_bytes(), vacant as u64);
        }
    }

    #[test]
    fn control_literals_keep_the_typed_fallback_and_canonical_comparison() {
        use precision_project_format::{StoredRootError, open_stored_root};

        let identity = EditionIdentity::new(InputIdentity::from_digest([0xab; 32]));
        let bytes = encode_record(&NamespaceControl {
            observed: identity,
            confirmed: Some(identity),
            state: NamespaceState::Current,
        })
        .unwrap();
        let text = String::from_utf8(bytes.clone()).unwrap();
        let malformed = [
            text.replacen("abab", "ABab", 1),
            text.replacen("abab", "ab", 1),
            text.replace("abababab", "invalid!"),
            text.replacen("abab", r"\u0061bab", 1),
            text.replace(r#""current""#, r#""curr\u0065nt""#),
            text.replace(
                r#"{"state":"current"}"#,
                r#"{"cause":{"cause":"invoking"},"state":"current"}"#,
            ),
        ];
        assert_eq!(
            canonical_current_digest(&bytes).map(<[u8; 64]>::as_slice),
            Some(identity.identity().to_string().as_bytes())
        );
        for source in &malformed {
            assert!(
                canonical_current_digest(source.as_bytes()).is_none(),
                "{source}"
            );
        }
        let noncanonical = text.replace(r#"","observed""#, r#"", "observed""#);
        assert!(canonical_current_digest(noncanonical.as_bytes()).is_none());
        let limit = size_of::<ReservedControlReferences<'_, '_, ResourceBounds>>() as u64
            + CURRENT_DIGEST_WORKSPACE as u64;
        let bounded = ResourceBounds::builder().pass_memory_bytes(limit).build();
        let compact = ScopedMemory::new(&bounded);
        let facts = NamespaceControl::read_source(&bytes, &compact)
            .unwrap()
            .continue_value()
            .unwrap();
        assert_eq!(facts.references(), &ControlReferences::Current(identity));
        drop(facts);
        assert_eq!(compact.retained_bytes(), 0);
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        for mode in [EmissionMode::Record, EmissionMode::Identity] {
            let open = |bytes: &[u8]| {
                open_stored_object::<NamespaceControl, _, 3>(bytes, mode, &memory)
                    .map(|flow| flow.map_continue(drop))
            };
            assert!(open(&bytes).unwrap().is_continue());
            for source in &malformed {
                let actual = open(source.as_bytes()).unwrap_err();
                let ordinary =
                    open_stored_root::<NamespaceControl, _>(source.as_bytes(), mode, &memory)
                        .unwrap_err();
                assert_eq!(format!("{actual:?}"), format!("{ordinary:?}"), "{source}");
            }
            assert!(matches!(
                open(malformed[3].as_bytes()),
                Err(StoredRootError::NotCanonical)
            ));
            assert!(matches!(
                open(malformed[4].as_bytes()),
                Err(StoredRootError::NotCanonical)
            ));
        }
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn current_requires_the_same_observed_and_confirmed_source() {
        let observed = EditionIdentity::new(InputIdentity::of_content(b"observed"));
        let historical = EditionIdentity::new(InputIdentity::of_content(b"historical"));
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        for confirmed in [None, Some(historical)] {
            let bytes = encode_record(&NamespaceControl {
                observed,
                confirmed,
                state: NamespaceState::Current,
            })
            .unwrap();
            let refusal = NamespaceControl::read_source(&bytes, &memory).unwrap_err();
            let crate::DerivedError::StoredRow(source) = refusal else {
                panic!("unexpected refusal: {refusal:?}");
            };
            let cause = source.downcast_ref::<ControlProjectionError>().unwrap();
            match confirmed {
                None => assert!(matches!(
                    cause,
                    ControlProjectionError::CurrentWithoutConfirmed
                )),
                Some(_) => assert!(
                    matches!(cause, ControlProjectionError::CurrentWithHistoricalBaseline {
                    observed: actual, confirmed: previous,
                } if *actual == observed && *previous == historical)
                ),
            }
            assert_eq!(memory.retained_bytes(), 0);
        }
    }

    #[test]
    fn detached_pending_state_keeps_the_complete_model_refusals() {
        use precision_project_format::{StoredRootError, open_stored_root};

        let observed = EditionIdentity::new(InputIdentity::of_content(b"observed"));
        let confirmed = EditionIdentity::new(InputIdentity::of_content(b"previous"));
        let control = NamespaceControl {
            observed,
            confirmed: Some(confirmed),
            state: NamespaceState::Pending {
                cause: PendingCause::Drift {
                    confirmed: confirmed.identity(),
                    observed: observed.identity(),
                },
            },
        };
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let bytes = encode_record(&control).unwrap();
        let detached = |bytes: &[u8]| {
            open_stored_object::<NamespaceControl, _, 3>(bytes, EmissionMode::Record, &memory)
                .map(|result| result.map_continue(drop))
        };
        let ordinary = |bytes: &[u8]| {
            open_stored_root::<NamespaceControl, _>(bytes, EmissionMode::Record, &memory)
                .map(|result| result.map_continue(drop))
        };
        assert!(detached(&bytes).unwrap().is_continue());
        assert!(ordinary(&bytes).unwrap().is_continue());
        let ControlFlow::Continue(facts) = NamespaceControl::read_source(&bytes, &memory).unwrap()
        else {
            panic!("unexpected stop");
        };
        assert_eq!(
            facts.references(),
            &ControlReferences::Pending {
                observed,
                confirmed: Some(confirmed),
            }
        );
        drop(facts);

        let text = String::from_utf8(bytes).unwrap();
        let escaped = text.replace(r#""pending""#, r#""pend\u0069ng""#);
        assert!(matches!(
            detached(escaped.as_bytes()),
            Err(StoredRootError::NotCanonical)
        ));
        assert!(matches!(
            ordinary(escaped.as_bytes()),
            Err(StoredRootError::NotCanonical)
        ));
        for field in ["confirmed", "observed"] {
            let mut malformed = serde_json::to_value(&control).unwrap();
            malformed["state"]["cause"][field] = serde_json::json!("bad digest");
            let invalid = encode_record(&malformed).unwrap();
            assert_eq!(
                format!("{:?}", detached(&invalid).unwrap_err()),
                format!("{:?}", ordinary(&invalid).unwrap_err()),
            );
        }
        let mut malformed = serde_json::to_value(&control).unwrap();
        malformed["state"]["state"] = serde_json::json!("current");
        let invalid = encode_record(&malformed).unwrap();
        let detached_error = detached(&invalid).unwrap_err();
        let ordinary_error = ordinary(&invalid).unwrap_err();
        assert_eq!(format!("{detached_error:?}"), format!("{ordinary_error:?}"));

        malformed["state"]["state"] = serde_json::json!("pending");
        malformed["state"]["cause"] = serde_json::json!({"cause": "unknown"});
        let invalid = encode_record(&malformed).unwrap();
        let detached_error = detached(&invalid).unwrap_err();
        let ordinary_error = ordinary(&invalid).unwrap_err();
        assert!(matches!(
            &detached_error,
            StoredRootError::Model {
                source: ObjectModelError::Members(CollectionSourceError::Element {
                    index: 2,
                    source: NamespaceControlSourceError::Field2 { .. },
                }),
            }
        ));
        assert_eq!(format!("{detached_error:?}"), format!("{ordinary_error:?}"));
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn current_and_fixed_pending_controls_fit_the_original_complete_owner_allowance() {
        use precision_project_format::{StoredRootError, open_stored_root};

        let observed = EditionIdentity::new(InputIdentity::of_content(b"observed"));
        let bounded = ResourceBounds::builder().pass_memory_bytes(14_336).build();
        let memory = ScopedMemory::new(&bounded);
        let sibling = memory.reserve(32).unwrap();
        let ordinary_bounds = ResourceBounds::default();
        let ordinary = ScopedMemory::new(&ordinary_bounds);
        let pending_states = [
            PendingCause::ChangedReads,
            PendingCause::Invoking,
            PendingCause::MissingOutput,
            PendingCause::RecipeChanged,
            PendingCause::ReconstructionRequired,
            PendingCause::RetentionBound {
                limit: crate::RetentionLimit::EntryCount,
            },
            PendingCause::RetentionBound {
                limit: crate::RetentionLimit::PassMemory,
            },
        ]
        .into_iter()
        .map(|cause| NamespaceState::Pending { cause });
        for state in [NamespaceState::Current].into_iter().chain(pending_states) {
            let current = state == NamespaceState::Current;
            let control = NamespaceControl {
                observed,
                confirmed: Some(observed),
                state,
            };
            let bytes = encode_record(&control).unwrap();
            let facts = NamespaceControl::read_source(&bytes, &memory)
                .unwrap()
                .continue_value()
                .unwrap();
            let expected = if current {
                ControlReferences::Current(observed)
            } else {
                ControlReferences::Pending {
                    observed,
                    confirmed: Some(observed),
                }
            };
            assert_eq!(facts.references(), &expected);
            drop(facts);
            for mode in [EmissionMode::Record, EmissionMode::Identity] {
                assert!(
                    open_stored_root::<NamespaceControl, _>(&bytes, mode, &ordinary)
                        .unwrap()
                        .is_continue()
                );
                assert!(
                    open_stored_object::<NamespaceControl, _, 3>(&bytes, mode, &memory)
                        .unwrap()
                        .is_continue()
                );
            }
            assert_eq!(memory.retained_bytes(), 32);
        }

        let escaped = encode_record(&NamespaceControl {
            observed,
            confirmed: Some(observed),
            state: NamespaceState::Pending {
                cause: PendingCause::ReconstructionRequired,
            },
        })
        .unwrap();
        let escaped = String::from_utf8(escaped).unwrap().replace(
            r#""reconstruction_required""#,
            r#""reconstruction_\u0072equired""#,
        );
        assert!(matches!(
            open_stored_object::<NamespaceControl, _, 3>(
                escaped.as_bytes(),
                EmissionMode::Record,
                &ordinary
            ),
            Err(StoredRootError::NotCanonical),
        ));
        assert!(matches!(
            open_stored_root::<NamespaceControl, _>(
                escaped.as_bytes(),
                EmissionMode::Record,
                &ordinary
            ),
            Err(StoredRootError::NotCanonical),
        ));
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
        assert_eq!(ordinary.retained_bytes(), 0);
    }

    #[test]
    fn detached_cycle_uses_the_original_indexed_refusal_and_legacy_fallback() {
        use precision_project_format::{StoredRootError, open_stored_root};
        use serde_json::json;

        let observed = EditionIdentity::new(InputIdentity::of_content(b"observed"));
        let member = NamespaceId::new(InputIdentity::of_content(b"dependency"));
        let mut namespaces = vec![serde_json::to_value(member).unwrap(); 64];
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let detached = |bytes: &[u8]| {
            open_stored_object::<NamespaceControl, _, 3>(bytes, EmissionMode::Record, &memory)
                .map(|verdict| verdict.map_continue(drop))
        };
        let ordinary = |bytes: &[u8]| {
            open_stored_root::<NamespaceControl, _>(bytes, EmissionMode::Record, &memory)
                .map(|verdict| verdict.map_continue(drop))
        };
        let encode = |namespaces: &[serde_json::Value]| {
            encode_record(&json!({
                "observed": observed, "confirmed": null,
                "state": { "state": "pending", "cause": { "cause": "cycle", "namespaces": namespaces } },
            })).unwrap()
        };
        let canonical = encode(&namespaces);
        let escaped = String::from_utf8(canonical)
            .unwrap()
            .replace(r#""cycle""#, r#""cyc\u006ce""#);
        assert!(matches!(
            detached(escaped.as_bytes()),
            Err(StoredRootError::NotCanonical)
        ));
        assert!(matches!(
            ordinary(escaped.as_bytes()),
            Err(StoredRootError::NotCanonical)
        ));

        namespaces.push(json!("invalid"));
        let text = String::from_utf8(encode(&namespaces)).unwrap();
        namespaces.pop();
        // A member that is no string, then one that is a number beyond the safe range, which no value can encode.
        for bytes in [
            text.clone().into_bytes(),
            text.replace(r#""invalid""#, "9007199254740992")
                .into_bytes(),
        ] {
            let actual = detached(&bytes).unwrap_err();
            let expected = ordinary(&bytes).unwrap_err();
            assert_eq!(format!("{actual:?}"), format!("{expected:?}"));
        }
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn references_are_retained_without_copying_complete_cycle_membership() {
        let observed = EditionIdentity::new(InputIdentity::of_content(b"observed"));
        let confirmed = EditionIdentity::new(InputIdentity::of_content(b"confirmed"));
        assert_ne!(observed.identity(), confirmed.identity());
        let control = NamespaceControl {
            observed,
            confirmed: Some(confirmed),
            state: NamespaceState::Pending {
                cause: PendingCause::Cycle {
                    namespaces: (0_u64..128)
                        .map(|index| {
                            NamespaceId::new(InputIdentity::of_content(&index.to_be_bytes()))
                        })
                        .collect(),
                },
            },
        };
        let bytes = encode_record(&control).unwrap();
        let bounds = ResourceBounds::builder().pass_memory_bytes(16_384).build();
        let memory = ScopedMemory::new(&bounds);
        let ControlFlow::Continue(facts) = NamespaceControl::read_source(&bytes, &memory).unwrap()
        else {
            panic!("unexpected stop")
        };
        assert_eq!(
            facts.references(),
            &ControlReferences::Pending {
                observed,
                confirmed: Some(confirmed),
            }
        );
        assert_eq!(memory.retained_bytes(), size_of_val(&facts) as u64);
        drop(facts);
        assert_eq!(memory.retained_bytes(), 0);
        let current = NamespaceControl {
            state: NamespaceState::Current,
            confirmed: Some(observed),
            ..control
        };
        let bytes = encode_record(&current).unwrap();
        let ControlFlow::Continue(facts) = NamespaceControl::read_source(&bytes, &memory).unwrap()
        else {
            panic!("unexpected stop")
        };
        assert_eq!(facts.references(), &ControlReferences::Current(observed));
        assert_eq!(
            memory.retained_bytes(),
            (size_of_val(&facts) - size_of::<EditionIdentity>()) as u64,
        );
    }

    #[test]
    fn role_references_admit_overlapping_results_before_source_projection() {
        let control = NamespaceControl {
            observed: EditionIdentity::new(InputIdentity::of_content(b"source")),
            confirmed: Some(EditionIdentity::new(InputIdentity::of_content(b"source"))),
            state: NamespaceState::Current,
        };
        let bytes = encode_record(&control).unwrap();
        let result_bytes = size_of::<ReservedControlReferences<'_, '_, ResourceBounds>>() as u64;
        let minimum = result_bytes;
        let bounds = ResourceBounds::builder()
            .pass_memory_bytes(minimum - 1)
            .build();
        let memory = ScopedMemory::new(&bounds);
        assert!(matches!(
            NamespaceControl::read_source(b"{", &memory),
            Err(DerivedError::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory, limit, attempted,
            })) if limit == minimum - 1 && attempted == minimum
        ));
        assert_eq!(memory.retained_bytes(), 0);
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let ControlFlow::Continue(first) = NamespaceControl::read_source(&bytes, &memory).unwrap()
        else {
            panic!("unexpected stop")
        };
        let ControlFlow::Continue(second) = NamespaceControl::read_source(&bytes, &memory).unwrap()
        else {
            panic!("unexpected stop")
        };
        let compact_bytes = result_bytes - size_of::<EditionIdentity>() as u64;
        assert_eq!(memory.retained_bytes(), compact_bytes * 2);
        drop(first);
        assert_eq!(memory.retained_bytes(), compact_bytes);
        assert!(second.references().current());
        drop(second);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn verified_control_keeps_the_caller_account_at_its_measured_boundary() {
        let observed = EditionIdentity::new(InputIdentity::of_content(b"observed"));
        let control = NamespaceControl {
            observed,
            confirmed: None,
            state: NamespaceState::Pending {
                cause: PendingCause::ReconstructionRequired,
            },
        };
        let bytes = encode_record(&control).unwrap();
        let record = RecordingAdmission {
            bounds: ResourceBounds::default(),
            peak: std::cell::Cell::new(0),
        };
        let memory = ScopedMemory::new(&record);
        let sibling = memory.reserve(32).unwrap();
        let ControlFlow::Continue(facts) = NamespaceControl::read_source(&bytes, &memory).unwrap()
        else {
            panic!("unexpected stop");
        };
        assert_eq!(facts.references().observed(), observed);
        assert_eq!(facts.references().confirmed(), None);
        assert!(!facts.references().current());
        drop(facts);
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        let peak = record.peak.get();

        for limit in [peak - 1, peak] {
            let admission = RecordingAdmission {
                bounds: ResourceBounds::builder().pass_memory_bytes(limit).build(),
                peak: std::cell::Cell::new(0),
            };
            let memory = ScopedMemory::new(&admission);
            let sibling = memory.reserve(32).unwrap();
            let result = NamespaceControl::read_source(&bytes, &memory);
            if limit == peak {
                let ControlFlow::Continue(facts) = result.unwrap() else {
                    panic!("unexpected stop at the measured limit");
                };
                drop(facts);
            } else {
                assert!(
                    matches!(&result, Err(DerivedError::Bound(ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory, limit: actual, attempted,
                })) if *actual == limit && *attempted == peak),
                    "{result:?}"
                );
            }
            assert_eq!(memory.retained_bytes(), 32);
            drop(sibling);
            assert_eq!(memory.retained_bytes(), 0);
        }
    }
}
