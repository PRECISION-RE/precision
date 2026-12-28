use std::{error::Error, marker::PhantomData, ops::ControlFlow};

use precision_binary_model::InputIdentity;
#[cfg(test)]
use precision_project_format::{
    CanonicalStoredObject, EmissionMode, open_stored_object_with_members_in,
};
use precision_project_format::{
    CanonicalStoredRoot, CanonicalStoredRootMembers, StoredInspectionReply, StoredObjectModel,
};
use precision_resource_bounds::ResourceAdmission;
use precision_resource_bounds::{MemoryReservation, ScopedMemory};
use precision_wire_model::{
    Projection, ProjectionError, SourceContext, SourceModel, WireNode, projection_checkpoint,
    projection_checkpoint_after,
};

#[cfg(test)]
use super::NamespaceHeader;
use super::kind_counts::KindCounts;
#[cfg(test)]
use super::stored_row::open_row_via;
use super::stored_row::{StoredReadRefusal, replay_member_in};
use crate::derived::DerivedError;

type MeasureReadRefusal<A> = StoredReadRefusal<<A as ResourceAdmission>::Error>;
type MeasureRead<T, A> = Result<ControlFlow<(), T>, MeasureReadRefusal<A>>;
type BoundSource<'source, 'memory, 'resources, A, Output> =
    (Output, &'source [u8], &'memory ScopedMemory<'resources, A>);
type BoundMeasure<'source, 'memory, 'resources, A, Measure, Output> = Result<
    ControlFlow<
        (),
        (
            Measure,
            BoundSource<'source, 'memory, 'resources, A, Output>,
        ),
    >,
    DerivedError,
>;

macro_rules! field_matches {
    ($context:expr, $name:expr, $expected:expr) => {
        match $name.try_equals_in($expected, $context)? {
            ControlFlow::Continue(matched) => matched,
            ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
        }
    };
}

#[derive(Clone, Copy)]
pub(super) enum ProductionField {
    ReadRevision,
    Mapping,
    Evidence,
    Bytes,
    Memory,
    Counts,
    ContentDigest,
    Namespace,
    Recipe,
    ProducingAttestation,
}

impl ProductionField {
    pub(super) const NAMES: [&'static str; 10] = [
        "read_revision",
        "mapping",
        "evidence",
        "bytes",
        "memory",
        "counts",
        "content_digest",
        "namespace",
        "recipe",
        "producing_attestation",
    ];

    #[expect(
        clippy::indexing_slicing,
        reason = "each variant is the position of its name"
    )]
    pub(super) const fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    fn present<A: ResourceAdmission + ?Sized>(
        self,
        fields: &ProductionFields<'_, '_, '_, '_, A>,
    ) -> Result<bool, MeasureReadRefusal<A>> {
        required(fields.is_null(self as usize), self.name()).map(|null| !null)
    }

    fn read_unsigned<A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized>(
        self,
        fields: &ProductionFields<'_, '_, '_, '_, A>,
    ) -> MeasureRead<u64, A> {
        match fields
            .read_unsigned_literal(self as usize)
            .map_err(StoredReadRefusal::replay)?
        {
            ControlFlow::Continue(Some(value)) => Ok(ControlFlow::Continue(value)),
            ControlFlow::Continue(None) => self.read::<u64, _, _>(fields, |_, value| {
                unsigned(value, self.name()).map(ControlFlow::Continue)
            }),
            ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
        }
    }

    pub(super) fn read_literal_identity<
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    >(
        self,
        fields: &ProductionFields<'_, '_, '_, '_, A>,
    ) -> MeasureRead<Option<InputIdentity>, A> {
        fields
            .read_sha256_literal(self as usize)
            .map_err(StoredReadRefusal::replay)
    }

    fn read_identity<A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized>(
        self,
        fields: &ProductionFields<'_, '_, '_, '_, A>,
    ) -> MeasureRead<InputIdentity, A> {
        match self.read_literal_identity(fields)? {
            ControlFlow::Continue(Some(digest)) => Ok(ControlFlow::Continue(digest)),
            ControlFlow::Continue(None) => self.replay_identity(fields),
            ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
        }
    }

    fn replay_identity<A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized>(
        self,
        fields: &ProductionFields<'_, '_, '_, '_, A>,
    ) -> MeasureRead<InputIdentity, A> {
        self.read::<InputIdentity, _, _>(fields, |context, value| match value {
            WireNode::Text(text) => InputIdentity::parse_source_text_in(text, context)
                .map_err(StoredReadRefusal::Identity),
            _ => Err(StoredReadRefusal::row(MeasureProjectionError::NotText {
                field: self.name(),
            })),
        })
    }

    pub(super) fn read<Model, A, Output>(
        self,
        fields: &ProductionFields<'_, '_, '_, '_, A>,
        mut project: impl FnMut(&SourceContext<'_>, WireNode<'_>) -> MeasureRead<Output, A>,
    ) -> MeasureRead<Output, A>
    where
        Model: SourceModel,
        Model::Error: Send + Sync,
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        required(fields.is_null(self as usize), self.name())?;
        let bytes = precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<Option<Output>>(),
                size_of::<MeasureRead<Output, A>>(),
                size_of::<
                    Result<
                        Projection,
                        precision_wire_model::ProjectionVisitError<MeasureReadRefusal<A>>,
                    >,
                >(),
                size_of_val(&project),
            ],
        )?;
        let frame = fields.memory().reserve(bytes);
        if projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _frame = frame.map_err(StoredReadRefusal::Admission)?;
        let mut output = None;
        let replayed = replay_member_in::<Model, _, MeasureReadRefusal<A>, { Self::NAMES.len() }>(
            fields,
            self as usize,
            |context, value| {
                let projected = precision_wire_model::try_project(value, &mut |node| {
                    Ok::<_, MeasureReadRefusal<A>>(
                        project(context, node)?.map_continue(|value| output = Some(value)),
                    )
                })
                .map_err(StoredReadRefusal::from)?;
                Ok(projected.into())
            },
        )?;
        let ControlFlow::Continue(result) = replayed else {
            return Ok(ControlFlow::Break(()));
        };
        result?;
        Ok(ControlFlow::Continue(required(output, self.name())?))
    }
}

pub(super) type ProductionFields<'row, 'source, 'memory, 'resources, A> =
    CanonicalStoredRootMembers<
        'row,
        'source,
        'memory,
        'resources,
        A,
        { ProductionField::NAMES.len() },
    >;

// Numeric and digest replies occupy the same space in successive phases.
const NAMESPACE_MEASURE_DIRECT_SLOTS: usize = {
    let unsigned = size_of::<Option<u64>>();
    let digest = size_of::<Option<InputIdentity>>();
    if unsigned > digest { unsigned } else { digest }
};
const fn measure_accumulator_bytes<A: ResourceAdmission + ?Sized>() -> usize {
    size_of::<NamespaceMeasures>() + size_of::<Option<MeasureReadRefusal<A>>>()
}

const fn measure_direct_bytes<A: ResourceAdmission + ?Sized>() -> u64 {
    let collecting = measure_accumulator_bytes::<A>() + NAMESPACE_MEASURE_DIRECT_SLOTS;
    let transfer = size_of::<MeasureRead<NamespaceMeasures, A>>();
    // A complete measures result consumes the collected fields. A field
    // refusal can coexist with the part of the accumulator already filled.
    if collecting > transfer {
        collecting as u64
    } else {
        transfer as u64
    }
}

fn measure_collection_bytes<A: ResourceAdmission + ?Sized>() -> u64 {
    (size_of::<(KindCounts, [u64; 2], Option<u64>)>() + size_of::<Option<MeasureReadRefusal<A>>>())
        as u64
}

fn measure_delivery_bytes<A: ResourceAdmission + ?Sized>() -> u64 {
    measure_accumulator_bytes::<A>().max(size_of::<MeasureRead<NamespaceMeasures, A>>()) as u64
}

const fn measure_projection_bytes<A: ResourceAdmission + ?Sized>() -> u64 {
    let fallback = measure_accumulator_bytes::<A>()
        + size_of::<(
            Option<KindCounts>,
            Option<u64>,
            Option<u64>,
            Option<InputIdentity>,
        )>()
        + size_of::<[bool; KindCounts::MEMBERS.len()]>();
    let direct = measure_direct_bytes::<A>();
    if fallback as u64 > direct {
        fallback as u64
    } else {
        direct
    }
}

#[cfg(test)]
const NAMESPACE_MEASURE_PROJECTION_BYTES: u64 =
    measure_projection_bytes::<precision_resource_bounds::ResourceBounds>();

/// Fixed header facts consumed by namespace-row integrity verification.
#[derive(Debug)]
pub(crate) struct NamespaceMeasures {
    /// Actual per-kind item counts claimed by the header.
    pub(super) counts: KindCounts,
    /// Claimed item and index key/value bytes.
    pub(super) bytes: u64,
    /// Claimed stored item value bytes.
    pub(super) memory: u64,
    /// Expected complete framed row digest.
    pub(super) content_digest: InputIdentity,
    /// Qualification mapping is present.
    pub(super) mapping_present: bool,
    /// Qualification evidence memo is present.
    pub(super) evidence_present: bool,
    /// An accepted execution view requires a producing attestation.
    pub(super) read_revision_present: bool,
}

/// Fixed facts required before exposing metadata for a verified edition.
#[derive(Debug)]
pub(super) struct NamespaceMetadataMeasures {
    content_digest: InputIdentity,
    read_revision_present: bool,
    digest_offset: Option<std::num::NonZeroU16>,
}

/// The acceptance fact required when verifying an attestation's owner.
#[derive(Debug)]
pub(super) struct AttestationOwnerMeasure(bool);

impl precision_project_format::StoredInspectionFields for NamespaceMeasures {}

pub(super) trait ProductionMeasure:
    Sized + precision_project_format::StoredInspectionFields
{
    fn projection_bytes<A: ResourceAdmission + ?Sized>() -> u64;

    fn initial_projection_bytes<A: ResourceAdmission + ?Sized>() -> u64 {
        Self::projection_bytes::<A>()
    }

    fn project<'workspace, 'resources, A, Destination, const TRANSFERRED: bool>(
        fields: &ProductionFields<'_, '_, 'workspace, 'resources, A>,
        vacant_reply: Option<&mut MemoryReservation<'workspace, 'resources, A>>,
    ) -> MeasureRead<Self, A>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized;

    fn read_revision_present(&self) -> bool;

    fn inventory(&self) -> Option<&NamespaceMeasures> {
        None
    }

    fn with_source_binding<'source, 'memory, 'resources, A, Output>(
        self,
        _restoration_space: usize,
        bind: impl FnOnce(
            u64,
        ) -> Result<
            ControlFlow<(), BoundSource<'source, 'memory, 'resources, A, Output>>,
            DerivedError,
        >,
    ) -> BoundMeasure<'source, 'memory, 'resources, A, Self, Output>
    where
        A: ResourceAdmission + ?Sized,
    {
        Ok(bind(size_of::<(Self, bool, bool)>() as u64)?.map_continue(|source| (self, source)))
    }
}

pub(super) trait ProductionDigest: ProductionMeasure {
    fn content_digest(&self) -> InputIdentity;
}

impl ProductionMeasure for NamespaceMeasures {
    fn projection_bytes<A: ResourceAdmission + ?Sized>() -> u64 {
        measure_projection_bytes::<A>()
    }

    fn initial_projection_bytes<A: ResourceAdmission + ?Sized>() -> u64 {
        measure_direct_bytes::<A>()
    }

    fn project<'workspace, 'resources, A, Destination, const TRANSFERRED: bool>(
        fields: &ProductionFields<'_, '_, 'workspace, 'resources, A>,
        vacant_reply: Option<&mut MemoryReservation<'workspace, 'resources, A>>,
    ) -> MeasureRead<Self, A>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        // The full inventory still carries its available byte count into
        // the selected fields alongside the borrowed grant.
        let vacancy = const {
            StoredInspectionReply::<10>::measurement_vacancy::<Destination, TRANSFERRED>()
                .saturating_sub(size_of::<usize>())
        };
        Self::project_selected(fields, vacant_reply.map(|reply| (&*reply, vacancy)))
    }

    fn read_revision_present(&self) -> bool {
        self.read_revision_present
    }

    fn inventory(&self) -> Option<&NamespaceMeasures> {
        Some(self)
    }
}

impl ProductionDigest for NamespaceMeasures {
    fn content_digest(&self) -> InputIdentity {
        self.content_digest
    }
}

impl ProductionMeasure for NamespaceMetadataMeasures {
    fn projection_bytes<A: ResourceAdmission + ?Sized>() -> u64 {
        // The verified literal returns into its own source result. The
        // enclosing inspection owns the converted diagnostic and final facts.
        let literal = size_of::<
            Result<
                ControlFlow<(), Option<InputIdentity>>,
                precision_project_format::SourceError<A::Error, std::convert::Infallible>,
            >,
        >();
        (literal.max(size_of::<Self>()) + size_of::<MemoryReservation<'_, '_, A>>()) as u64
    }

    fn project<'workspace, 'resources, A, Destination, const TRANSFERRED: bool>(
        fields: &ProductionFields<'_, '_, 'workspace, 'resources, A>,
        vacant_reply: Option<&mut MemoryReservation<'workspace, 'resources, A>>,
    ) -> MeasureRead<Self, A>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        let bytes = Self::projection_bytes::<A>();
        let payload = bytes - size_of::<MemoryReservation<'_, '_, A>>() as u64;
        if let Some(reply) = vacant_reply
            && const {
                StoredInspectionReply::<10>::measurement_vacancy::<Destination, TRANSFERRED>()
                    as u64
            } >= payload
        {
            if projection_checkpoint()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            return Self::project_fields::<A, Destination, TRANSFERRED>(fields, Some(reply), || {});
        }
        let admitted = fields.memory().reserve(bytes);
        if projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let admitted = admitted.map_err(StoredReadRefusal::Admission)?;
        Self::project_fields::<A, Destination, TRANSFERRED>(fields, None, || drop(admitted))
    }

    fn read_revision_present(&self) -> bool {
        self.read_revision_present
    }

    fn with_source_binding<'source, 'memory, 'resources, A, Output>(
        self,
        restoration_space: usize,
        bind: impl FnOnce(
            u64,
        ) -> Result<
            ControlFlow<(), BoundSource<'source, 'memory, 'resources, A, Output>>,
            DerivedError,
        >,
    ) -> BoundMeasure<'source, 'memory, 'resources, A, Self, Output>
    where
        A: ResourceAdmission + ?Sized,
    {
        type Spelling = [u8; precision_binary_model::SHA256_HEX_CHARS];
        let decode =
            InputIdentity::hexadecimal_decoding_workspace() + size_of::<Option<&Spelling>>();
        let Some(offset) = self.digest_offset.filter(|_| restoration_space >= decode) else {
            return Ok(
                bind(size_of::<(Self, bool, bool)>() as u64)?.map_continue(|source| (self, source))
            );
        };
        let Self {
            read_revision_present,
            ..
        } = self;
        let compact = size_of::<(std::num::NonZeroU16, bool, bool, bool)>() as u64;
        let ControlFlow::Continue(source) = bind(compact)? else {
            return Ok(ControlFlow::Break(()));
        };
        // The binding returns the same immutable bytes as the original read.
        // Its retired document and the original measure admit the recovery.
        let start = usize::from(offset.get());
        let literal = source
            .1
            .get(start..)
            .and_then(|bytes| bytes.strip_prefix(b"\""))
            .and_then(|bytes| {
                bytes.split_first_chunk::<{ precision_binary_model::SHA256_HEX_CHARS }>()
            })
            .filter(|(_, suffix)| suffix.starts_with(b"\""))
            .map(|(literal, _)| literal);
        let content_digest = literal
            .and_then(InputIdentity::from_hexadecimal_digest)
            .ok_or(DerivedError::UnreportedSourceInspection)?;
        let measures = Self {
            content_digest,
            read_revision_present,
            digest_offset: Some(offset),
        };
        Ok(ControlFlow::Continue((measures, source)))
    }
}

impl NamespaceMetadataMeasures {
    fn project_fields<'workspace, 'resources, A, Destination, const TRANSFERRED: bool>(
        fields: &ProductionFields<'_, '_, 'workspace, 'resources, A>,
        vacant_reply: Option<&mut MemoryReservation<'workspace, 'resources, A>>,
        retire: impl FnOnce(),
    ) -> MeasureRead<Self, A>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        let digest = ProductionField::ContentDigest;
        let index = digest as usize;
        let literal = match vacant_reply {
            Some(reply) => fields.read_sha256_literal_in::<Destination, TRANSFERRED>(index, reply),
            None => fields.read_sha256_literal(index),
        };
        let (content_digest, digest_offset) = match literal.map_err(StoredReadRefusal::replay)? {
            ControlFlow::Continue(Some(identity)) => {
                (identity, fields.passive_sha256_literal_offset(index))
            }
            ControlFlow::Continue(None) => {
                retire();
                if projection_checkpoint()?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                let ControlFlow::Continue(identity) = digest.replay_identity(fields)? else {
                    return Ok(ControlFlow::Break(()));
                };
                (identity, None)
            }
            ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
        };
        Ok(ControlFlow::Continue(Self {
            content_digest,
            read_revision_present: ProductionField::ReadRevision.present(fields)?,
            digest_offset,
        }))
    }
}

impl ProductionDigest for NamespaceMetadataMeasures {
    fn content_digest(&self) -> InputIdentity {
        self.content_digest
    }
}

impl ProductionMeasure for AttestationOwnerMeasure {
    // The receiver already admits the typed result. A lookup retains only
    // the optional presence flag from the checked member table.
    fn projection_bytes<A: ResourceAdmission + ?Sized>() -> u64 {
        size_of::<Option<bool>>() as u64
    }

    fn project<'workspace, 'resources, A, Destination, const TRANSFERRED: bool>(
        fields: &ProductionFields<'_, '_, 'workspace, 'resources, A>,
        vacant_reply: Option<&mut MemoryReservation<'workspace, 'resources, A>>,
    ) -> MeasureRead<Self, A>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        if let Some(reply) = vacant_reply
            && std::ptr::eq(fields.memory(), reply.workspace())
            && fields
                .memory()
                .admission()
                .live_memory_admission_is_passive()
            && const {
                StoredInspectionReply::<10>::measurement_vacancy::<Destination, TRANSFERRED>()
                    as u64
            }
            .min(reply.retained_bytes())
                >= Self::projection_bytes::<A>()
        {
            if projection_checkpoint()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            return Ok(ControlFlow::Continue(Self(
                ProductionField::ReadRevision.present(fields)?,
            )));
        }
        let presence = fields.memory().reserve(Self::projection_bytes::<A>());
        if projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _presence = presence.map_err(StoredReadRefusal::Admission)?;
        Ok(ControlFlow::Continue(Self(
            ProductionField::ReadRevision.present(fields)?,
        )))
    }

    fn read_revision_present(&self) -> bool {
        self.0
    }
}

/// Fixed facts retaining their reservation independently of source bytes.
#[derive(Debug)]
pub(crate) struct ReservedNamespaceMeasures<
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
    M = NamespaceMeasures,
> {
    measures: M,
    reservation: MemoryReservation<'memory, 'resources, A>,
}

impl<A: ResourceAdmission + ?Sized> ReservedNamespaceMeasures<'_, '_, A> {
    /// Expected complete item-row digest from verified fixed facts.
    pub(crate) const fn content_digest(&self) -> InputIdentity {
        self.measures.content_digest
    }
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized, M>
    ReservedNamespaceMeasures<'memory, 'resources, A, M>
{
    /// Borrows the fixed facts while their reservation remains live.
    pub(super) fn measures(&self) -> &M {
        &self.measures
    }

    /// Moves a checked measure and its original live allocation into its consumer.
    pub(super) fn into_parts(self) -> (M, MemoryReservation<'memory, 'resources, A>) {
        (self.measures, self.reservation)
    }

    /// Fixed facts and their result reservation, admitted before projection or measurement.
    pub(super) const fn from_admitted(
        measures: M,
        reservation: MemoryReservation<'memory, 'resources, A>,
    ) -> Self {
        Self {
            measures,
            reservation,
        }
    }
}

/// Receives the checked measures either under a separate lease or in the caller's admitted result.
pub(super) trait ProductionMeasureOutput<'memory, 'resources, A: ResourceAdmission + ?Sized>:
    Sized
{
    type Measure: ProductionMeasure;
    type Reservation;

    const SEPARATELY_ADMITTED_BYTES: usize;

    fn reserve(
        memory: &'memory ScopedMemory<'resources, A>,
        spare: u64,
    ) -> Result<Self::Reservation, A::Error>;
    fn from_source_grant(
        measures: Self::Measure,
        receipt: MemoryReservation<'memory, 'resources, A>,
    ) -> Self;
    fn measures(&self) -> &Self::Measure;
}

impl<'memory, 'resources, A, M> ProductionMeasureOutput<'memory, 'resources, A>
    for ReservedNamespaceMeasures<'memory, 'resources, A, M>
where
    A: ResourceAdmission + ?Sized,
    M: ProductionMeasure,
{
    type Measure = M;
    type Reservation = MemoryReservation<'memory, 'resources, A>;

    const SEPARATELY_ADMITTED_BYTES: usize = size_of::<Self>();

    fn reserve(
        memory: &'memory ScopedMemory<'resources, A>,
        spare: u64,
    ) -> Result<Self::Reservation, A::Error> {
        memory.reserve((Self::SEPARATELY_ADMITTED_BYTES as u64).saturating_sub(spare))
    }

    fn from_source_grant(
        measures: M,
        mut receipt: MemoryReservation<'memory, 'resources, A>,
    ) -> Self {
        let retired = receipt.retained_bytes() - Self::SEPARATELY_ADMITTED_BYTES as u64;
        let released = receipt.shrink(retired);
        debug_assert!(released);
        Self::from_admitted(measures, receipt)
    }

    fn measures(&self) -> &M {
        &self.measures
    }
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized>
    ProductionMeasureOutput<'memory, 'resources, A> for AttestationOwnerMeasure
{
    type Measure = Self;
    type Reservation = ();

    const SEPARATELY_ADMITTED_BYTES: usize = 0;

    fn reserve(_: &'memory ScopedMemory<'resources, A>, _: u64) -> Result<(), A::Error> {
        Ok(())
    }

    fn from_source_grant(
        measures: Self,
        _receipt: MemoryReservation<'memory, 'resources, A>,
    ) -> Self {
        measures
    }

    fn measures(&self) -> &Self {
        self
    }
}

impl NamespaceMeasures {
    /// Consumes fixed facts while their completed-result reservation remains live.
    ///
    /// # Errors
    /// Original canonical source, fixed projection admission or consumer failure.
    #[cfg(test)]
    pub(super) fn with_source<Visitor>(
        bytes: &[u8],
        memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
        mut visit: impl FnMut(&Self) -> Result<(), Visitor>,
    ) -> Result<ControlFlow<(), Result<(), Visitor>>, DerivedError> {
        let ControlFlow::Continue(reserved) = Self::read_source(bytes, memory)? else {
            return Ok(ControlFlow::Break(()));
        };
        Ok(ControlFlow::Continue(visit(reserved.measures())))
    }

    /// Admits fixed facts before reading a borrowed header, retaining no source bytes.
    ///
    /// # Errors
    /// Original canonical source or fixed projection admission failure.
    #[cfg(test)]
    pub(super) fn read_source<'memory, 'resources, A>(
        bytes: &[u8],
        memory: &'memory ScopedMemory<'resources, A>,
    ) -> Result<ControlFlow<(), ReservedNamespaceMeasures<'memory, 'resources, A>>, DerivedError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        Ok(
            Self::read_source_as::<NamespaceHeader, A, _>(bytes, memory, open_header, |_, _| {
                Ok(ControlFlow::Continue(()))
            })?
            .map_continue(|(measures, ())| measures),
        )
    }

    /// Reads only the fixed measures and the fields requested by the canonical row owner.
    #[cfg(test)]
    pub(super) fn read_source_as<'source, 'memory, 'resources, Root, A, Output>(
        bytes: &'source [u8],
        memory: &'memory ScopedMemory<'resources, A>,
        open: OpenProduction<'source, 'memory, 'resources, A, Root>,
        after: impl FnMut(
            &ProductionFields<'_, 'source, 'memory, 'resources, A>,
            &Self,
        ) -> MeasureRead<Output, A>,
    ) -> Result<
        ControlFlow<(), NamespaceSourceInspection<'memory, 'resources, A, Output>>,
        DerivedError,
    >
    where
        Root: StoredObjectModel<{ ProductionField::NAMES.len() }>,
        Root::Error: Send + Sync,
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        Self::read_projected_source::<
            Root,
            A,
            ReservedNamespaceMeasures<'memory, 'resources, A>,
            Output,
        >(bytes, memory, open, after, |_| {
            Ok(ControlFlow::Continue(()))
        })
    }

    /// Uses the same canonical source and typed failure path for either fixed result.
    #[cfg(test)]
    pub(super) fn read_projected_source<
        'source,
        'memory,
        'resources,
        Root,
        A,
        MeasureOutput,
        Output,
    >(
        bytes: &'source [u8],
        memory: &'memory ScopedMemory<'resources, A>,
        open: OpenProduction<'source, 'memory, 'resources, A, Root>,
        mut after: impl FnMut(
            &ProductionFields<'_, 'source, 'memory, 'resources, A>,
            &MeasureOutput::Measure,
        ) -> MeasureRead<Output, A>,
        verify: impl FnOnce(
            &CanonicalStoredRoot<'source, 'memory, 'resources, A, Root>,
        ) -> Result<ControlFlow<()>, DerivedError>,
    ) -> Result<ControlFlow<(), (MeasureOutput, Output)>, DerivedError>
    where
        Root: StoredObjectModel<{ ProductionField::NAMES.len() }>,
        Root::Error: Send + Sync,
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
        MeasureOutput: ProductionMeasureOutput<'memory, 'resources, A>,
    {
        Self::read_projected_source_with::<Root, A, MeasureOutput, Output, Output, (), _>(
            bytes,
            memory,
            ((), 0, 0),
            move |bytes, grant, inspect| {
                let ControlFlow::Continue((mut row, mut grant)) = open(bytes, grant)? else {
                    return Ok(ControlFlow::Break(()));
                };
                let result = inspect.project::<A, MeasureOutput::Measure, Output>(
                    &mut grant,
                    &mut |visitor| {
                        if Root::MEMBERS == ProductionField::NAMES {
                            row.with_declared_members_releasing_layout(visitor)
                        } else {
                            row.with_source_members_releasing_layout(
                                &ProductionField::NAMES,
                                visitor,
                            )
                        }
                    },
                    StoredInspectionReply::default(),
                    |(), _, _, _| Ok(ControlFlow::Continue(None)),
                );
                Ok(ControlFlow::Continue((row.into_root(), grant, result)))
            },
            move |(), fields, measures, _| after(fields, measures),
            move |(), row, output| Ok(verify(row)?.map_continue(|()| output)),
        )
    }

    /// Projects a fixed result from one shared original source locator.
    pub(super) fn read_projected_source_with<
        'source,
        'memory,
        'resources,
        Root,
        A,
        MeasureOutput,
        Selected,
        Output,
        Locator,
        After,
    >(
        bytes: &'source [u8],
        memory: &'memory ScopedMemory<'resources, A>,
        (locator, spare, opening_bytes): (Locator, u64, usize),
        open: impl FnOnce(
            &'source [u8],
            MemoryReservation<'memory, 'resources, A>,
            InspectionPlan<Locator, After>,
        ) -> Result<
            ControlFlow<
                (),
                OpenedInspection<
                    'source,
                    'memory,
                    'resources,
                    A,
                    Root,
                    MeasureOutput::Measure,
                    Selected,
                    Locator,
                >,
            >,
            DerivedError,
        >,
        after: After,
        verify: impl FnOnce(
            Locator,
            &CanonicalStoredRoot<'source, 'memory, 'resources, A, Root>,
            Selected,
        ) -> Result<ControlFlow<(), Output>, DerivedError>,
    ) -> Result<ControlFlow<(), (MeasureOutput, Output)>, DerivedError>
    where
        Root: StoredObjectModel<{ ProductionField::NAMES.len() }>,
        Root::Error: Send + Sync,
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
        MeasureOutput: ProductionMeasureOutput<'memory, 'resources, A>,
        After: FnMut(
            &Locator,
            &ProductionFields<'_, 'source, 'memory, 'resources, A>,
            &MeasureOutput::Measure,
            (&MemoryReservation<'memory, 'resources, A>, usize),
        ) -> MeasureRead<Selected, A>,
    {
        let verify_bytes = size_of_val(&verify);
        let ControlFlow::Continue(prepared) = Self::prepare_projected_source_with::<
            Root,
            A,
            MeasureOutput,
            Selected,
            Output,
            Locator,
            After,
        >(
            bytes,
            memory,
            (locator, spare, opening_bytes),
            open,
            after,
            verify_bytes,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        prepared.finish((), |locator, row, selected, ()| {
            verify(locator, &row, selected)
        })
    }

    /// Delivers the original row and its selected facts after the observation
    /// has finished. A caller can now retire its observation before verification.
    pub(super) fn prepare_projected_source_with<
        'source,
        'memory,
        'resources,
        Root,
        A,
        MeasureOutput,
        Selected,
        Output,
        Locator,
        After,
    >(
        bytes: &'source [u8],
        memory: &'memory ScopedMemory<'resources, A>,
        (locator, spare, opening_bytes): (Locator, u64, usize),
        open: impl FnOnce(
            &'source [u8],
            MemoryReservation<'memory, 'resources, A>,
            InspectionPlan<Locator, After>,
        ) -> Result<
            ControlFlow<
                (),
                OpenedInspection<
                    'source,
                    'memory,
                    'resources,
                    A,
                    Root,
                    MeasureOutput::Measure,
                    Selected,
                    Locator,
                >,
            >,
            DerivedError,
        >,
        after: After,
        verify_bytes: usize,
    ) -> PreparedInspection<'source, 'memory, 'resources, Root, A, MeasureOutput, Selected, Locator>
    where
        Root: StoredObjectModel<{ ProductionField::NAMES.len() }>,
        Root::Error: Send + Sync,
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
        MeasureOutput: ProductionMeasureOutput<'memory, 'resources, A>,
        After: FnMut(
            &Locator,
            &ProductionFields<'_, 'source, 'memory, 'resources, A>,
            &MeasureOutput::Measure,
            (&MemoryReservation<'memory, 'resources, A>, usize),
        ) -> MeasureRead<Selected, A>,
    {
        if projection_checkpoint()
            .map_err(DerivedError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        if Self::check_inspection_capacity::<A, MeasureOutput>(memory, spare)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let inspect = InspectionPlan { locator, after };
        let plan_bytes = size_of_val(&inspect);
        let source_bytes = precision_wire_model::checked_workspace_size(
            0,
            &[
                plan_bytes,
                size_of_val(&open).max(opening_bytes),
                verify_bytes,
            ],
        )
        .map_err(DerivedError::from)?;
        let source_workspace = memory.reserve(source_bytes);
        if projection_checkpoint()
            .map_err(DerivedError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let source_workspace = source_workspace.map_err(Into::<DerivedError>::into)?;
        let ControlFlow::Continue((opened_row, mut source_workspace, inspected)) =
            open(bytes, source_workspace, inspect)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let row = opened_row;
        // The narrow refusal still occupies the source grant. Transfer it
        // into the return before releasing the grant on the error path.
        let ControlFlow::Continue(mut inspected) = inspected.map_err(DerivedError::from)? else {
            return Ok(ControlFlow::Break(()));
        };
        let inspected_callback = (plan_bytes - size_of::<Locator>()) as u64;
        if projection_checkpoint()
            .map_err(DerivedError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let released = source_workspace.shrink(inspected_callback);
        debug_assert!(released);
        if projection_checkpoint()
            .map_err(DerivedError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        // The selected measure and binding occupy the original inspection
        // reply while the canonical record's identity is checked.
        let retained = retained_production_reply::<MeasureOutput::Measure, Selected, Output>();
        // The borrowed part stays alive until the original outer result
        // receives the measure and binding. Release only our own addition.
        let capacity = inspection_capacity::<MeasureOutput::Measure, Selected, Locator, A>() as u64;
        let retired = capacity.saturating_sub(retained.max(inspected.borrowed_reply));
        let released = source_workspace.shrink(retired);
        debug_assert!(released);
        inspected.borrowed_reply = inspected.borrowed_reply.min(retained);
        let receiving = retained.saturating_sub(capacity);
        if receiving != 0 {
            let admitted = source_workspace.grow(receiving);
            if projection_checkpoint()
                .map_err(DerivedError::from)?
                .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            admitted.map_err(Into::<DerivedError>::into)?;
        }
        let transfer = (MeasureOutput::SEPARATELY_ADMITTED_BYTES as u64)
            .saturating_sub(source_workspace.retained_bytes());
        if transfer != 0 {
            if projection_checkpoint()
                .map_err(DerivedError::from)?
                .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            let admitted = source_workspace.grow(transfer);
            if projection_checkpoint()
                .map_err(DerivedError::from)?
                .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            admitted.map_err(Into::<DerivedError>::into)?;
        }
        Ok(ControlFlow::Continue(InspectedProductionRow {
            row,
            source_workspace,
            inspected,
        }))
    }

    fn check_inspection_capacity<'memory, 'resources, A, MeasureOutput>(
        memory: &'memory ScopedMemory<'resources, A>,
        spare: u64,
    ) -> Result<ControlFlow<()>, DerivedError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
        MeasureOutput: ProductionMeasureOutput<'memory, 'resources, A>,
    {
        // Both admission checks are temporary. Each can consult the same
        // vacant part of the original reply before inspection uses it.
        // The completed measure still takes over its full source grant.
        let result_minimum = MeasureOutput::reserve(memory, spare);
        if projection_checkpoint()
            .map_err(DerivedError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        drop(result_minimum.map_err(Into::<DerivedError>::into)?);
        let projection_bytes = if spare != 0
            && memory.admission().live_memory_admission_is_passive()
            && memory.admission().local_source_checkpoint_is_inert()
        {
            // The validated field selection admits a wider replay if it is needed.
            MeasureOutput::Measure::initial_projection_bytes::<A>()
        } else {
            MeasureOutput::Measure::projection_bytes::<A>()
        };
        let projection_minimum = memory.reserve(projection_bytes.saturating_sub(spare));
        if projection_checkpoint()
            .map_err(DerivedError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        drop(projection_minimum.map_err(Into::<DerivedError>::into)?);
        Ok(ControlFlow::Continue(()))
    }

    fn project_selected<'workspace, 'resources, A>(
        fields: &ProductionFields<'_, '_, 'workspace, 'resources, A>,
        vacant_reply: Option<(&MemoryReservation<'workspace, 'resources, A>, usize)>,
    ) -> MeasureRead<Self, A>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        use ProductionField::{
            Bytes, ContentDigest, Counts, Evidence, Mapping, Memory, ReadRevision,
        };
        let memory = fields.memory();
        let (borrowed, defer_digest, collecting) = Self::measurement_plan(memory, vacant_reply);
        let projection = memory.reserve(collecting.saturating_sub(borrowed));
        if projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let mut projection = projection.map_err(StoredReadRefusal::Admission)?;
        let ControlFlow::Continue(bytes) = Bytes.read_unsigned(fields)? else {
            return Ok(ControlFlow::Break(()));
        };
        let ControlFlow::Continue(memory) = Memory.read_unsigned(fields)? else {
            return Ok(ControlFlow::Break(()));
        };
        let mut values = [0; KindCounts::MEMBERS.len()];
        let counts = match fields
            .fill_verified_unsigned_values(Counts as usize, &KindCounts::MEMBERS, &mut values)
            .map_err(StoredReadRefusal::replay)?
        {
            ControlFlow::Continue(true) => {
                let [
                    claims,
                    reads,
                    references,
                    refusals,
                    return_queries,
                    return_reads,
                ] = values;
                KindCounts {
                    claims,
                    reads,
                    references,
                    return_reads,
                    return_queries,
                    refusals,
                }
            }
            ControlFlow::Continue(false) => {
                let fallback_bytes = measure_projection_bytes::<A>()
                    .saturating_sub(borrowed)
                    .saturating_sub(projection.retained_bytes());
                if grow_measure_projection(&mut projection, fallback_bytes)?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                let ControlFlow::Continue(projected) =
                    Counts.read::<KindCounts, _, _>(fields, project_counts)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                let released = projection.shrink(fallback_bytes);
                debug_assert!(released);
                projected
            }
            ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
        };
        if defer_digest {
            // The unsigned reply and counter writer have retired. Admit
            // the digest and the complete measurement in their common slot.
            let delivery = measure_delivery_bytes::<A>();
            let additional = delivery
                .saturating_sub(borrowed)
                .saturating_sub(projection.retained_bytes());
            if additional != 0 && grow_measure_projection(&mut projection, additional)?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
        }
        let ControlFlow::Continue(content_digest) = ContentDigest.read_identity(fields)? else {
            return Ok(ControlFlow::Break(()));
        };
        Ok(ControlFlow::Continue(Self {
            counts,
            bytes,
            memory,
            content_digest,
            mapping_present: Mapping.present(fields)?,
            evidence_present: Evidence.present(fields)?,
            read_revision_present: ReadRevision.present(fields)?,
        }))
    }

    fn measurement_plan<'resources, A>(
        memory: &ScopedMemory<'resources, A>,
        vacant_reply: Option<(&MemoryReservation<'_, 'resources, A>, usize)>,
    ) -> (u64, bool, u64)
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        let direct = measure_direct_bytes::<A>();
        let borrowed = vacant_reply
            .filter(|(grant, _)| {
                std::ptr::eq(memory, grant.workspace())
                    && memory.admission().live_memory_admission_is_passive()
                    && memory.admission().local_source_checkpoint_is_inert()
            })
            .map_or(0, |(grant, vacant)| {
                (vacant as u64).min(grant.retained_bytes()).min(direct)
            });
        let defer_digest = borrowed != 0
            && memory
                .retained_bytes()
                .checked_add(direct - borrowed)
                .and_then(|extent| memory.admission().check_pass_memory_extent(extent))
                .is_some_and(|checked| checked.is_err())
            && memory
                .retained_bytes()
                .checked_add(
                    measure_collection_bytes::<A>()
                        .max(measure_delivery_bytes::<A>())
                        .saturating_sub(borrowed),
                )
                .and_then(|extent| memory.admission().check_pass_memory_extent(extent))
                .is_some_and(|checked| checked.is_ok());
        let collecting = if defer_digest {
            measure_collection_bytes::<A>()
        } else {
            direct
        };
        (borrowed, defer_digest, collecting)
    }
}

fn grow_measure_projection<A: ResourceAdmission + ?Sized>(
    projection: &mut MemoryReservation<'_, '_, A>,
    additional: u64,
) -> MeasureRead<(), A> {
    let admitted = projection.grow(additional);
    if projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    admitted.map_err(StoredReadRefusal::Admission)?;
    Ok(ControlFlow::Continue(()))
}

/// Captures production inspection inputs before the canonical object is ready.
pub(super) struct InspectionPlan<Locator, After> {
    locator: Locator,
    after: After,
}

pub(super) struct InspectedProduction<Measure, Output, Locator> {
    measures: Measure,
    output: Output,
    locator: Locator,
    borrowed_reply: u64,
}

/// Source-owned facts waiting for semantic and physical identity checks.
pub(super) struct InspectedProductionRow<
    'source,
    'memory,
    'resources,
    Root,
    A,
    MeasureOutput,
    Selected,
    Locator,
> where
    Root: StoredObjectModel<{ ProductionField::NAMES.len() }>,
    A: ResourceAdmission + ?Sized,
    MeasureOutput: ProductionMeasureOutput<'memory, 'resources, A>,
{
    row: CanonicalStoredRoot<'source, 'memory, 'resources, A, Root>,
    source_workspace: MemoryReservation<'memory, 'resources, A>,
    inspected: InspectedProduction<MeasureOutput::Measure, Selected, Locator>,
}

impl<'source, 'memory, 'resources, Root, A, MeasureOutput, Selected, Locator>
    InspectedProductionRow<'source, 'memory, 'resources, Root, A, MeasureOutput, Selected, Locator>
where
    Root: StoredObjectModel<{ ProductionField::NAMES.len() }>,
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    MeasureOutput: ProductionMeasureOutput<'memory, 'resources, A>,
{
    pub(super) fn unused_original_reply(
        &self,
        reservation: &MemoryReservation<'memory, 'resources, A>,
        bytes: u64,
    ) -> Result<u64, DerivedError> {
        if !std::ptr::eq(self.source_workspace.workspace(), reservation.workspace())
            || bytes > reservation.retained_bytes()
        {
            return Err(DerivedError::UnreportedSourceInspection);
        }
        // The previously transferred facts still use part of the result.
        // Its remaining capacity includes the count passed to verification.
        bytes
            .checked_sub(self.inspected.borrowed_reply)
            .and_then(|unused| unused.checked_sub(size_of::<u64>() as u64))
            .ok_or(DerivedError::UnreportedSourceInspection)
    }

    pub(super) fn finish<Output, Context>(
        self,
        context: Context,
        verify: impl FnOnce(
            Locator,
            CanonicalStoredRoot<'source, 'memory, 'resources, A, Root>,
            Selected,
            Context,
        ) -> Result<ControlFlow<(), Output>, DerivedError>,
    ) -> Result<ControlFlow<(), (MeasureOutput, Output)>, DerivedError> {
        let Self {
            row,
            mut source_workspace,
            inspected,
        } = self;
        let InspectedProduction {
            measures,
            output,
            locator,
            borrowed_reply,
        } = inspected;
        if borrowed_reply == 0 {
            let inspection =
                retained_production_reply::<MeasureOutput::Measure, Selected, Output>();
            let verification = production_reply_bytes::<MeasureOutput::Measure, Output>(
                size_of::<(MeasureOutput::Measure, Selected)>(),
            );
            let owned = source_workspace
                .retained_bytes()
                .saturating_sub(MeasureOutput::SEPARATELY_ADMITTED_BYTES as u64);
            let retired = (inspection - verification).min(owned);
            let released = source_workspace.shrink(retired);
            debug_assert!(released);
        }
        let verified = verify(locator, row, output, context);
        let ControlFlow::Continue(output) = verified? else {
            return Ok(ControlFlow::Break(()));
        };
        if projection_checkpoint()
            .map_err(DerivedError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let reserved = MeasureOutput::from_source_grant(measures, source_workspace);
        Ok(ControlFlow::Continue((reserved, output)))
    }

    pub(super) fn source_grant_can_change_phase(&self, vacant_reply: u64) -> bool {
        let setup = super::emission::reused_hash_setup_bytes::<A>() + Self::hash_measure_bytes();
        self.source_workspace.has_unregistered_debit()
            && self
                .source_workspace
                .retained_bytes()
                .saturating_add(vacant_reply)
                >= setup as u64
    }

    fn hash_measure_bytes() -> usize {
        // The reused hash already carries the source reservation. The
        // measured facts alone remain live outside its working state.
        MeasureOutput::SEPARATELY_ADMITTED_BYTES
            .saturating_sub(size_of::<MemoryReservation<'memory, 'resources, A>>())
    }

    /// Completes identity checking with the original debit after semantic binding.
    /// The caller admits the live binding, locator and hash inputs in its result slot.
    pub(super) fn finish_with_identity<Output, Context>(
        self,
        context: Context,
        bind: impl FnOnce(
            Locator,
            CanonicalStoredRoot<'source, 'memory, 'resources, A, Root>,
            Selected,
            Context,
            u64,
        ) -> Result<
            ControlFlow<(), BoundSource<'source, 'memory, 'resources, A, Output>>,
            DerivedError,
        >,
        verify_identity: impl FnOnce(Locator, InputIdentity) -> Result<(), DerivedError>,
    ) -> Result<ControlFlow<(), (MeasureOutput, Output)>, DerivedError>
    where
        Locator: Copy,
        A::Error: Into<DerivedError>,
    {
        let admission = self.source_workspace.workspace().admission();
        if admission.live_memory_admission_is_passive()
            && admission.local_source_checkpoint_is_inert()
        {
            return self.finish_with_identity_in::<true, _, _>(context, bind, verify_identity);
        }
        self.finish_with_identity_in::<false, _, _>(context, bind, verify_identity)
    }

    fn finish_with_identity_in<const PASSIVE: bool, Output, Context>(
        self,
        context: Context,
        bind: impl FnOnce(
            Locator,
            CanonicalStoredRoot<'source, 'memory, 'resources, A, Root>,
            Selected,
            Context,
            u64,
        ) -> Result<
            ControlFlow<(), BoundSource<'source, 'memory, 'resources, A, Output>>,
            DerivedError,
        >,
        verify_identity: impl FnOnce(Locator, InputIdentity) -> Result<(), DerivedError>,
    ) -> Result<ControlFlow<(), (MeasureOutput, Output)>, DerivedError>
    where
        Locator: Copy,
        A::Error: Into<DerivedError>,
    {
        let Self {
            row,
            source_workspace,
            inspected,
        } = self;
        let InspectedProduction {
            measures,
            output,
            locator,
            borrowed_reply: _,
        } = inspected;
        let restoration_space = if PASSIVE {
            let retired = size_of::<CanonicalStoredRoot<'_, '_, '_, A, Root>>()
                .saturating_sub(size_of::<(&[u8], &ScopedMemory<'_, A>)>());
            size_of::<MeasureOutput::Measure>() + retired
                - size_of::<(std::num::NonZeroU16, bool)>()
        } else {
            0
        };
        let ControlFlow::Continue((measures, (binding, bytes, memory))) = measures
            .with_source_binding(restoration_space, |occupied| {
                bind(locator, row, output, context, occupied)
            })?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if !std::ptr::eq(memory, source_workspace.workspace()) {
            drop(binding);
            drop(measures);
            return Err(DerivedError::UnreportedSourceInspection);
        }
        let ready = super::emission::prepare_reused_hash::<A, PASSIVE>(
            source_workspace,
            Self::hash_measure_bytes(),
        );
        let ready = match ready {
            Ok(ControlFlow::Continue(ready)) => ready,
            Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
            Err(source) => {
                drop(binding);
                drop(measures);
                return Err(source.into_derived());
            }
        };
        let (ready, hashed) = ready.hash(bytes);
        let actual = match hashed {
            Ok(ControlFlow::Continue(actual)) => actual,
            Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
            Err(source) => {
                drop(ready);
                drop(binding);
                drop(measures);
                return Err(source.into_derived());
            }
        };
        verify_identity(locator, actual)?;
        if projection_checkpoint()
            .map_err(DerivedError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let reserved = MeasureOutput::from_source_grant(measures, ready.into_reservation());
        Ok(ControlFlow::Continue((reserved, binding)))
    }
}

pub(super) fn retained_production_reply<Measure, Selected, Output>() -> u64 {
    production_reply_bytes::<Measure, Output>(size_of::<(Measure, Selected, u64)>())
}

fn production_reply_bytes<Measure, Output>(selected: usize) -> u64 {
    let complete = size_of::<(Measure, Output)>();
    selected.max(size_of::<Option<Output>>()).max(complete) as u64
}

fn inspection_capacity<Measure, Output, Locator, A: ResourceAdmission + ?Sized>() -> usize {
    let delivered = size_of::<MeasureRead<InspectedProduction<Measure, Output, Locator>, A>>()
        - size_of::<Locator>();
    let selecting = size_of::<Option<MeasureRead<(Measure, Output), A>>>()
        .max(size_of::<Option<Output>>())
        + size_of::<u64>();
    selecting.max(delivered)
}

fn inspection_selection_bytes<Live, A: ResourceAdmission + ?Sized>(
    capacity: usize,
    terminal: usize,
) -> usize {
    if terminal == 0 {
        capacity
    } else {
        // A refusal can arrive before replay hands the carried receipt to the
        // binding. A completed measure also remains live during preparation.
        capacity.saturating_sub(terminal).max(size_of::<(
            Live,
            Result<(), MeasureReadRefusal<A>>,
            u64,
        )>())
    }
}

fn binding_selection_growth<Measure, A: ResourceAdmission + ?Sized>(
    capacity: usize,
    terminal: usize,
) -> usize {
    inspection_selection_bytes::<Measure, A>(capacity, terminal)
        - inspection_selection_bytes::<(), A>(capacity, terminal)
}

/// Borrows the inspection grant while the original terminal proof is live.
pub(super) struct TerminalSelectionLoan<
    'call,
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
    Destination,
> {
    grant: &'call MemoryReservation<'memory, 'resources, A>,
    destination: PhantomData<fn() -> Destination>,
}

impl<'call, 'memory, 'resources, A: ResourceAdmission + ?Sized, Measure, Output, Locator>
    TerminalSelectionLoan<'call, 'memory, 'resources, A, (Measure, Output, Locator)>
{
    pub(super) fn into_parts(
        self,
    ) -> (
        &'call MemoryReservation<'memory, 'resources, A>,
        impl FnOnce() -> usize,
    ) {
        (self.grant, Self::vacant_bytes)
    }

    fn vacant_bytes() -> usize {
        let capacity = inspection_capacity::<Measure, Output, Locator, A>();
        let terminal = StoredInspectionReply::<10>::terminal_receipt_bytes();
        let occupied = size_of::<Measure>() + size_of::<u64>() + size_of::<Self>();
        inspection_selection_bytes::<(), A>(capacity, terminal).saturating_sub(occupied)
    }
}

fn admit_binding_selection<Measure, A>(
    grant: &mut MemoryReservation<'_, '_, A>,
    measures: Measure,
    additional: usize,
) -> MeasureRead<Measure, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if additional == 0 {
        return Ok(ControlFlow::Continue(measures));
    }

    let tentative = (measures, grant.grow(additional as u64));
    let ControlFlow::Continue((measures, admitted)) = projection_checkpoint_after(tentative)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    if let Err(source) = admitted {
        drop(measures);
        return Err(StoredReadRefusal::Admission(source));
    }
    Ok(ControlFlow::Continue(measures))
}

fn finish_inspection_replay<Admission, Measure, Output>(
    projected: Result<
        Projection,
        precision_project_format::SourceError<Admission, std::convert::Infallible>,
    >,
    result: Option<Result<(Measure, Output), StoredReadRefusal<Admission>>>,
) -> Result<ControlFlow<(), (Measure, Output)>, StoredReadRefusal<Admission>>
where
    Admission: std::error::Error + Send + Sync + Into<DerivedError> + 'static,
{
    let measures = result.transpose()?;
    match projected {
        Ok(Projection::Completed) => measures
            .map(ControlFlow::Continue)
            .ok_or_else(|| StoredReadRefusal::row(MeasureProjectionError::MissingRoot)),
        Ok(Projection::Stopped) => Ok(ControlFlow::Break(())),
        Err(source) => {
            drop(measures);
            Err(StoredReadRefusal::replay(source))
        }
    }
}

impl<Locator, After> InspectionPlan<Locator, After> {
    pub(super) fn project<'source, 'memory, 'resources, A, Measure, Output>(
        self,
        grant: &mut MemoryReservation<'memory, 'resources, A>,
        replay: &mut precision_project_format::StoredMemberReplay<
            '_,
            'source,
            'memory,
            'resources,
            A,
            10,
        >,
        source_slot: StoredInspectionReply<10>,
        probe: impl Fn(
            &Locator,
            &ProductionFields<'_, 'source, 'memory, 'resources, A>,
            &Measure,
            TerminalSelectionLoan<'_, 'memory, 'resources, A, (Measure, Output, Locator)>,
        ) -> Result<ControlFlow<(), Option<Output>>, ProjectionError>,
    ) -> MeasureRead<InspectedProduction<Measure, Output, Locator>, A>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
        Measure: ProductionMeasure,
        After: FnMut(
            &Locator,
            &ProductionFields<'_, 'source, 'memory, 'resources, A>,
            &Measure,
            (&MemoryReservation<'memory, 'resources, A>, usize),
        ) -> MeasureRead<Output, A>,
    {
        if projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let capacity = inspection_capacity::<Measure, Output, Locator, A>();
        // The original source's empty reply admits the incoming count.
        // The inspection's own grant must admit that word before replay
        // starts using the original lending space for its preparation.
        let initial =
            inspection_selection_bytes::<(), A>(capacity, source_slot.transferred_terminal_bytes());
        let source_slot = source_slot.limit_vacant_bytes(initial.saturating_sub(size_of::<u64>()));
        let inspection = grant.grow((initial - source_slot.vacant_bytes()) as u64);
        if projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        inspection.map_err(StoredReadRefusal::Admission)?;
        let Self { locator, mut after } = self;
        let inspected = precision_wire_model::with_typed_failure_scope(|capture| {
            let mut result = None;
            let mut inspect = |fields: &ProductionFields<'_, 'source, 'memory, 'resources, A>| {
                let outcome = Self::select_measurement::<A, Measure, Output>(
                    (&locator, &mut after),
                    fields,
                    grant,
                    source_slot,
                    result.is_none(),
                    capacity,
                    &probe,
                );
                match outcome {
                    Ok(ControlFlow::Continue(output)) => {
                        result = Some(Ok(output));
                        ControlFlow::Continue(())
                    }
                    Ok(ControlFlow::Break(())) => ControlFlow::Break(()),
                    Err(source) => {
                        result = match capture.capture() {
                            Ok(true) => Some(Err(source)),
                            Ok(false) => None,
                            Err(source) => Some(Err(source.into())),
                        };
                        ControlFlow::Break(())
                    }
                }
            };
            let projected = replay(&mut inspect);
            finish_inspection_replay(projected, result)
        })
        .map_err(|source| match source {
            precision_wire_model::TypedFailureBoundaryError::Operation(source) => source,
            precision_wire_model::TypedFailureBoundaryError::Unreported => {
                StoredReadRefusal::Unreported
            }
        })?;
        drop(after);
        let terminal = source_slot.transferred_terminal_bytes();
        let retired = (inspection_selection_bytes::<(), A>(capacity, terminal) + terminal)
            .saturating_sub(capacity);
        if retired != 0 {
            let released = grant.shrink(retired as u64);
            debug_assert!(released);
        }
        Ok(
            inspected.map_continue(|(measures, output)| InspectedProduction {
                measures,
                output,
                locator,
                borrowed_reply: source_slot.vacant_bytes() as u64,
            }),
        )
    }

    fn select_measurement<'source, 'memory, 'resources, A, Measure, Output>(
        (locator, after): (&Locator, &mut After),
        fields: &ProductionFields<'_, 'source, 'memory, 'resources, A>,
        grant: &mut MemoryReservation<'memory, 'resources, A>,
        source_slot: StoredInspectionReply<10>,
        vacant_reply: bool,
        capacity: usize,
        probe: &impl Fn(
            &Locator,
            &ProductionFields<'_, 'source, 'memory, 'resources, A>,
            &Measure,
            TerminalSelectionLoan<'_, 'memory, 'resources, A, (Measure, Output, Locator)>,
        ) -> Result<ControlFlow<(), Option<Output>>, ProjectionError>,
    ) -> MeasureRead<(Measure, Output), A>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
        Measure: ProductionMeasure,
        After: FnMut(
            &Locator,
            &ProductionFields<'_, 'source, 'memory, 'resources, A>,
            &Measure,
            (&MemoryReservation<'memory, 'resources, A>, usize),
        ) -> MeasureRead<Output, A>,
    {
        // The initial measurement runs before this callback
        // writes a verdict. Only the same passive ledger can
        // lend the vacant result. Its type carries the capacity
        // without an additional runtime loan argument.
        let vacant = if vacant_reply
            && std::ptr::eq(grant.workspace(), fields.memory())
            && fields
                .memory()
                .admission()
                .live_memory_admission_is_passive()
        {
            Some(&mut *grant)
        } else {
            None
        };
        let projected = if source_slot.transferred_terminal_bytes() == 0 {
            Measure::project::<A, Option<MeasureRead<(Measure, Output), A>>, false>(fields, vacant)?
        } else {
            Measure::project::<A, Option<MeasureRead<(Measure, Output), A>>, true>(fields, vacant)?
        };
        let ControlFlow::Continue(measures) = projected else {
            return Ok(ControlFlow::Break(()));
        };
        let ControlFlow::Continue(measures) = projection_checkpoint_after(measures)? else {
            return Ok(ControlFlow::Break(()));
        };
        let occupied = size_of::<Measure>()
            + size_of::<u64>()
            + size_of::<(&MemoryReservation<'_, '_, A>, usize)>();
        if source_slot.transferred_terminal_bytes() != 0 {
            let loan = TerminalSelectionLoan {
                grant,
                destination: PhantomData,
            };
            match probe(locator, fields, &measures, loan) {
                Ok(ControlFlow::Continue(Some(binding))) => {
                    return Ok(ControlFlow::Continue((measures, binding)));
                }
                Ok(ControlFlow::Continue(None)) => {}
                Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
                Err(source) => {
                    drop(measures);
                    return Err(source.into());
                }
            }
        }
        let ControlFlow::Continue(measures) = admit_binding_selection(
            grant,
            measures,
            binding_selection_growth::<Measure, A>(
                capacity,
                source_slot.transferred_terminal_bytes(),
            ),
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let available = inspection_selection_bytes::<Measure, A>(
            capacity,
            source_slot.transferred_terminal_bytes(),
        )
        .saturating_sub(occupied);
        let prepared = after(locator, fields, &measures, (&*grant, available));
        let outcome = prepared.map(|flow| flow.map_continue(|output| (measures, output)));
        let additional = binding_selection_growth::<Measure, A>(
            capacity,
            source_slot.transferred_terminal_bytes(),
        );
        if additional != 0 {
            let released = grant.shrink(additional as u64);
            debug_assert!(released);
        }
        outcome
    }
}

/// Opened row with its grant and the measures its inspection selected.
type OpenedInspection<'source, 'memory, 'resources, A, Root, Measure, Selected, Locator> = (
    CanonicalStoredRoot<'source, 'memory, 'resources, A, Root>,
    MemoryReservation<'memory, 'resources, A>,
    MeasureRead<InspectedProduction<Measure, Selected, Locator>, A>,
);

/// Inspected row whose verification its caller still owes, or a source stop.
type PreparedInspection<'source, 'memory, 'resources, Root, A, MeasureOutput, Selected, Locator> =
    Result<
        ControlFlow<
            (),
            InspectedProductionRow<
                'source,
                'memory,
                'resources,
                Root,
                A,
                MeasureOutput,
                Selected,
                Locator,
            >,
        >,
        DerivedError,
    >;

/// Opens a production row under the reservation of its caller.
#[cfg(test)]
type OpenProduction<'source, 'memory, 'resources, A, Root> = fn(
    &'source [u8],
    MemoryReservation<'memory, 'resources, A>,
) -> Result<
    ControlFlow<(), AdmittedProduction<'source, 'memory, 'resources, A, Root>>,
    DerivedError,
>;

#[cfg(test)]
type AdmittedProduction<'source, 'memory, 'resources, A, Root> = (
    CanonicalStoredObject<'source, 'memory, 'resources, A, Root, { ProductionField::NAMES.len() }>,
    MemoryReservation<'memory, 'resources, A>,
);

#[cfg(test)]
type NamespaceSourceInspection<'memory, 'resources, A, Output> =
    (ReservedNamespaceMeasures<'memory, 'resources, A>, Output);

#[cfg(test)]
fn open_header<'source, 'memory, 'resources, A>(
    bytes: &'source [u8],
    root: MemoryReservation<'memory, 'resources, A>,
) -> Result<
    ControlFlow<(), AdmittedProduction<'source, 'memory, 'resources, A, NamespaceHeader>>,
    DerivedError,
>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    open_row_via(|| {
        open_stored_object_with_members_in::<NamespaceHeader, A, 10>(
            bytes,
            EmissionMode::Record,
            root,
        )
    })
}

fn required<T, Admission: Error + Send + Sync + 'static>(
    value: Option<T>,
    field: &'static str,
) -> Result<T, StoredReadRefusal<Admission>> {
    value.ok_or_else(|| StoredReadRefusal::row(MeasureProjectionError::Missing { field }))
}

fn unsigned<Admission: Error + Send + Sync + 'static>(
    value: WireNode<'_>,
    field: &'static str,
) -> Result<u64, StoredReadRefusal<Admission>> {
    match value {
        WireNode::Unsigned(value) => Ok(value),
        _ => Err(StoredReadRefusal::row(
            MeasureProjectionError::NotUnsigned { field },
        )),
    }
}

fn project_counts<Admission: Error + Send + Sync + 'static>(
    context: &precision_wire_model::SourceContext<'_>,
    value: WireNode<'_>,
) -> Result<ControlFlow<(), KindCounts>, StoredReadRefusal<Admission>> {
    let WireNode::Object(object) = value else {
        return Err(StoredReadRefusal::row(MeasureProjectionError::NotObject {
            field: "counts",
        }));
    };
    let mut counts = KindCounts::default();
    let (mut claims, mut reads, mut references, mut refusals, mut return_queries, mut return_reads) =
        (false, false, false, false, false, false);
    let outcome = precision_wire_model::try_visit_members(object, &mut |name, member| {
        let target = if field_matches!(context, name, "claims") {
            Some((&mut counts.claims, &mut claims, "claims"))
        } else if field_matches!(context, name, "reads") {
            Some((&mut counts.reads, &mut reads, "reads"))
        } else if field_matches!(context, name, "references") {
            Some((&mut counts.references, &mut references, "references"))
        } else if field_matches!(context, name, "refusals") {
            Some((&mut counts.refusals, &mut refusals, "refusals"))
        } else if field_matches!(context, name, "return_queries") {
            Some((
                &mut counts.return_queries,
                &mut return_queries,
                "return_queries",
            ))
        } else if field_matches!(context, name, "return_reads") {
            Some((&mut counts.return_reads, &mut return_reads, "return_reads"))
        } else {
            None
        };
        if let Some((target, present, field)) = target {
            *target = unsigned(member, field)?;
            *present = true;
        }
        Ok::<_, StoredReadRefusal<Admission>>(ControlFlow::Continue(()))
    })
    .map_err(StoredReadRefusal::from)?;
    if outcome == precision_wire_model::Projection::Stopped {
        return Ok(ControlFlow::Break(()));
    }
    let missing = if !claims {
        Some("claims")
    } else if !reads {
        Some("reads")
    } else if !references {
        Some("references")
    } else if !refusals {
        Some("refusals")
    } else if !return_queries {
        Some("return_queries")
    } else if !return_reads {
        Some("return_reads")
    } else {
        None
    };
    if let Some(field) = missing {
        return Err(StoredReadRefusal::row(MeasureProjectionError::Missing {
            field,
        }));
    }
    Ok(ControlFlow::Continue(counts))
}

/// A validated header view failed to deliver its fixed verification fields.
#[derive(Debug, thiserror::Error)]
enum MeasureProjectionError {
    #[error("validated header delivered no root")]
    MissingRoot,
    #[error("validated header omitted {field}")]
    Missing { field: &'static str },
    #[error("validated header field {field} is not an object")]
    NotObject { field: &'static str },
    #[error("validated header field {field} is not unsigned")]
    NotUnsigned { field: &'static str },
    #[error("validated header field {field} is not text")]
    NotText { field: &'static str },
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

    use crate::derived::tests::support::RecordingAdmission;

    #[test]
    fn the_root_grant_starts_after_scanning_and_spans_verification() {
        const SIBLING_BYTES: u64 = 17;
        const ROOT_BYTES: u64 =
            size_of::<CanonicalStoredRoot<'_, '_, '_, ResourceBounds, NamespaceHeader>>() as u64;
        const OPENER_BYTES: u64 = size_of::<fn()>() as u64;

        fn open<'source, 'memory, 'resources>(
            bytes: &'source [u8],
            root: MemoryReservation<'memory, 'resources, ResourceBounds>,
        ) -> Result<
            ControlFlow<
                (),
                AdmittedProduction<'source, 'memory, 'resources, ResourceBounds, NamespaceHeader>,
            >,
            DerivedError,
        > {
            assert_eq!(
                root.workspace().retained_bytes(),
                SIBLING_BYTES + OPENER_BYTES
            );
            open_header(bytes, root)
        }

        let bytes = precision_project_format::encode_record(
            &crate::derived::tests::support::stored_header(),
        )
        .unwrap();
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(SIBLING_BYTES).unwrap();
        let ControlFlow::Continue((measures, bytes)) = NamespaceMeasures::read_projected_source::<
            NamespaceHeader,
            _,
            ReservedNamespaceMeasures<'_, '_, ResourceBounds>,
            u64,
        >(
            &bytes,
            &memory,
            open,
            |_, measures| Ok(ControlFlow::Continue(measures.bytes)),
            |row| {
                let selected = size_of::<(NamespaceMeasures, u64)>() as u64;
                let delivery =
                    size_of::<ReservedNamespaceMeasures<'_, '_, ResourceBounds>>() as u64;
                let live = (OPENER_BYTES + ROOT_BYTES + selected).max(delivery);
                assert_eq!(row.memory().retained_bytes(), SIBLING_BYTES + live);
                Ok(ControlFlow::Continue(()))
            },
        )
        .unwrap() else {
            panic!("unexpected stop")
        };
        assert_eq!(bytes, measures.measures().bytes);
        assert_eq!(
            memory.retained_bytes(),
            SIBLING_BYTES + size_of_val(&measures) as u64
        );
        drop(measures);
        assert_eq!(memory.retained_bytes(), SIBLING_BYTES);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn the_stored_object_releases_its_root_grant_on_original_source_refusals() {
        use precision_project_format::{SourceError, StoredRootError};

        const SIBLING_BYTES: u64 = 17;
        const ROOT_BYTES: u64 =
            size_of::<CanonicalStoredRoot<'_, '_, '_, ResourceBounds, NamespaceHeader>>() as u64;
        let bounds = ResourceBounds::builder()
            .pass_memory_bytes(SIBLING_BYTES + ROOT_BYTES - 1)
            .build();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(SIBLING_BYTES).unwrap();
        let malformed = open_stored_object_with_members_in::<NamespaceHeader, _, 10>(
            b"!",
            EmissionMode::Record,
            memory.reserve(0).unwrap(),
        );
        assert!(matches!(
            malformed,
            Err(StoredRootError::Source {
                source: SourceError::Lexical { .. }
            })
        ));
        assert_eq!(memory.retained_bytes(), SIBLING_BYTES);
        drop(sibling);

        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(SIBLING_BYTES).unwrap();
        let mut noncanonical = vec![b' '];
        noncanonical.extend(
            precision_project_format::encode_record(
                &crate::derived::tests::support::stored_header(),
            )
            .unwrap(),
        );
        let opened = open_stored_object_with_members_in::<NamespaceHeader, _, 10>(
            &noncanonical,
            EmissionMode::Record,
            memory.reserve(1).unwrap(),
        );
        assert!(matches!(opened, Err(StoredRootError::NotCanonical)));
        assert_eq!(memory.retained_bytes(), SIBLING_BYTES);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn a_lexical_refusal_precedes_the_unused_inspection_output() {
        let result = size_of::<ReservedNamespaceMeasures<'_, '_, ResourceBounds>>() as u64;
        let limit = result.max(NAMESPACE_MEASURE_PROJECTION_BYTES);
        let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
        let memory = ScopedMemory::new(&bounds);
        let opened = NamespaceMeasures::read_source_as::<NamespaceHeader, _, [u8; 512]>(
            b"!",
            &memory,
            open_header,
            |_, _| panic!("a malformed record has no projected fields"),
        );
        assert!(
            matches!(opened, Err(DerivedError::StoredSource(_))),
            "{opened:?}"
        );
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn pending_source_stop_precedes_the_follow_up_slot_admission() {
        let limit = size_of::<ReservedNamespaceMeasures<'_, '_, ResourceBounds>>() as u64
            + NAMESPACE_MEASURE_PROJECTION_BYTES;
        let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
        let memory = ScopedMemory::new(&bounds);
        let result = precision_wire_model::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            let measured = NamespaceMeasures::read_source_as::<NamespaceHeader, _, u64>(
                b"{",
                &memory,
                open_header,
                |_, _| panic!("a pending stop must prevent inspection"),
            )
            .unwrap();
            assert!(measured.is_break());
            assert_eq!(memory.retained_bytes(), 0);
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(result, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source))
            if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }

    #[test]
    fn verified_counts_deliver_only_after_the_complete_literal_matches() {
        let mut header = crate::derived::tests::support::stored_header();
        header.counts = KindCounts {
            claims: 1,
            reads: 2,
            references: 3,
            refusals: 4,
            return_queries: 5,
            return_reads: 6,
        };
        let bytes = precision_project_format::encode_record(&header).unwrap();
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let ControlFlow::Continue((opened_row, root_grant)) =
            open_header(&bytes, memory.reserve(0).unwrap()).unwrap()
        else {
            panic!("verified header")
        };
        let row = opened_row;
        let projected = row
            .with_source_members(&ProductionField::NAMES, &mut |fields| {
                let mut names = KindCounts::MEMBERS;
                names[5] = "wrong_last_member";
                let mut counts = [77; KindCounts::MEMBERS.len()];
                assert_eq!(
                    fields
                        .fill_verified_unsigned_object(
                            ProductionField::Counts as usize,
                            &names,
                            &mut counts.each_mut()
                        )
                        .unwrap(),
                    ControlFlow::Continue(false)
                );
                assert_eq!(counts, [77; KindCounts::MEMBERS.len()]);
                assert_eq!(
                    fields
                        .fill_verified_unsigned_object(
                            ProductionField::Counts as usize,
                            &KindCounts::MEMBERS,
                            &mut counts.each_mut()
                        )
                        .unwrap(),
                    ControlFlow::Continue(true)
                );
                assert_eq!(counts, [1, 2, 3, 4, 5, 6]);
                counts.fill(77);
                assert_eq!(
                    fields
                        .fill_verified_unsigned_values(
                            ProductionField::Counts as usize,
                            &names,
                            &mut counts
                        )
                        .unwrap(),
                    ControlFlow::Continue(false)
                );
                assert_eq!(counts, [77; KindCounts::MEMBERS.len()]);
                assert_eq!(
                    fields
                        .fill_verified_unsigned_values(
                            ProductionField::Counts as usize,
                            &KindCounts::MEMBERS,
                            &mut counts
                        )
                        .unwrap(),
                    ControlFlow::Continue(true)
                );
                assert_eq!(counts, [1, 2, 3, 4, 5, 6]);
                ControlFlow::Continue(())
            })
            .unwrap();
        assert_eq!(projected, Projection::Completed);
        drop(row);
        drop(root_grant);
        let ControlFlow::Continue(measures) =
            NamespaceMeasures::read_source(&bytes, &memory).unwrap()
        else {
            panic!("verified measures")
        };
        assert_eq!(measures.measures().counts, header.counts);
    }

    #[test]
    fn fixed_facts_outlive_the_source_with_every_sibling_reservation_live() {
        let header = crate::derived::tests::support::stored_header();
        let bytes = precision_project_format::encode_record(&header).unwrap();
        let result_bytes = size_of::<ReservedNamespaceMeasures<'_, '_, ResourceBounds>>() as u64;
        let calibration = RecordingAdmission {
            bounds: ResourceBounds::default(),
            peak: std::cell::Cell::new(0),
        };
        let calibration_memory = ScopedMemory::new(&calibration);
        assert!(matches!(
            NamespaceMeasures::read_source(&bytes, &calibration_memory).unwrap(),
            ControlFlow::Continue(_)
        ));
        assert_eq!(calibration_memory.retained_bytes(), 0);
        let sibling_bytes = calibration.peak.get();
        let attempted_minimum =
            sibling_bytes + result_bytes + result_bytes.max(NAMESPACE_MEASURE_PROJECTION_BYTES);
        let limit = attempted_minimum - 1;
        let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
        let memory = ScopedMemory::new(&bounds);
        let ControlFlow::Continue(first) = NamespaceMeasures::read_source(&bytes, &memory).unwrap()
        else {
            panic!("unexpected stop")
        };
        drop(bytes);
        assert_eq!(first.measures().counts, header.counts);
        assert_eq!(first.measures().content_digest, header.content_digest);
        assert_eq!(memory.retained_bytes(), size_of_val(&first) as u64);
        let sibling = memory.reserve(sibling_bytes).unwrap();
        let refused = NamespaceMeasures::read_source(b"{", &memory).unwrap_err();
        assert!(matches!(refused,
            DerivedError::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory, limit: actual, attempted,
            }) if actual == limit && attempted == attempted_minimum
        ));
        assert_eq!(memory.retained_bytes(), sibling_bytes + result_bytes);
        drop(sibling);
        drop(first);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn the_validation_scratch_of_a_header_is_measured() {
        let mut cycle_peak = None;
        for members in [0_u64, 64, 128] {
            let mut header = crate::derived::tests::support::stored_header();
            if members != 0 {
                let mut namespaces: Vec<_> = (0..members)
                    .map(|ordinal| {
                        precision_claims::NamespaceId::new(InputIdentity::of_content(
                            &ordinal.to_be_bytes(),
                        ))
                    })
                    .collect();
                namespaces.sort_unstable();
                header.state = crate::derived::NamespaceState::Pending {
                    cause: crate::derived::PendingCause::Cycle { namespaces },
                };
            }
            let bytes = precision_project_format::encode_record(&header).unwrap();
            let admission = RecordingAdmission {
                bounds: ResourceBounds::default(),
                peak: std::cell::Cell::new(0),
            };
            let memory = ScopedMemory::new(&admission);
            let ControlFlow::Continue(result) =
                NamespaceMeasures::with_source(&bytes, &memory, |_| {
                    Ok::<_, std::convert::Infallible>(())
                })
                .unwrap()
            else {
                panic!("unexpected stop")
            };
            result.unwrap();
            let peak = admission.peak.get();
            assert!(peak > 0);
            if members != 0 {
                if let Some(previous) = cycle_peak {
                    assert_eq!(
                        peak, previous,
                        "cycle membership must be visited one identity at a time"
                    );
                }
                cycle_peak = Some(peak);
            }
            assert_eq!(memory.retained_bytes(), 0);
            for (limit, admitted) in [(peak - 1, false), (peak, true)] {
                let mut bounds = ResourceBounds::default();
                bounds.set_limit(ResourceBound::PassMemory, limit);
                let limited = RecordingAdmission {
                    bounds,
                    peak: std::cell::Cell::new(0),
                };
                let memory = ScopedMemory::new(&limited);
                let mut calls = 0;
                let outcome = NamespaceMeasures::with_source(&bytes, &memory, |_| {
                    calls += 1;
                    Ok::<_, std::convert::Infallible>(())
                });
                if admitted {
                    let ControlFlow::Continue(result) = outcome.unwrap() else {
                        panic!("unexpected stop")
                    };
                    result.unwrap();
                    assert_eq!(calls, 1);
                } else {
                    assert!(
                        matches!(outcome, Err(DerivedError::Bound(ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: actual, attempted })) if actual == limit && attempted == peak)
                    );
                    assert_eq!(calls, 0);
                }
                assert_eq!(memory.retained_bytes(), 0);
            }
            eprintln!("cycle_members={members} measured_header_source_peak={peak}");
        }
    }

    #[test]
    fn verification_facts_do_not_materialize_a_large_historical_recipe() {
        let header = crate::derived::tests::support::stored_header_with_frozen_inputs(10_000);
        let bytes = precision_project_format::encode_record(&header).unwrap();
        let mut bounds = ResourceBounds::default();
        bounds.set_limit(ResourceBound::PassMemory, 16 * 1024);
        assert!(bytes.len() as u64 > bounds.limit(ResourceBound::PassMemory));
        let memory = ScopedMemory::new(&bounds);
        let mut calls = 0;
        let allocations = allocation_counter::measure(|| {
            let ControlFlow::Continue(result) =
                NamespaceMeasures::with_source(&bytes, &memory, |measures| {
                    calls += 1;
                    assert_eq!(measures.counts, header.counts);
                    assert_eq!(measures.bytes, header.bytes);
                    assert_eq!(measures.memory, header.memory);
                    assert_eq!(measures.content_digest, header.content_digest);
                    assert_eq!(measures.mapping_present, header.mapping.is_some());
                    assert_eq!(measures.evidence_present, header.evidence.is_some());
                    assert_eq!(
                        measures.read_revision_present,
                        header.read_revision.is_some()
                    );
                    assert_eq!(
                        memory.retained_bytes(),
                        size_of::<ReservedNamespaceMeasures<'_, '_, ResourceBounds>>() as u64
                    );
                    Ok::<_, std::convert::Infallible>(())
                })
                .unwrap()
            else {
                panic!("unexpected stop")
            };
            result.unwrap();
        });
        assert_eq!(calls, 1);
        assert!(
            allocations.bytes_max <= bounds.limit(ResourceBound::PassMemory),
            "{allocations:?}"
        );
        eprintln!(
            "projection_bytes={} retained_result_bytes={} source_bytes={} allocation_peak_bytes={} workspace_limit={}",
            NAMESPACE_MEASURE_PROJECTION_BYTES,
            size_of::<ReservedNamespaceMeasures<'_, '_, ResourceBounds>>(),
            bytes.len(),
            allocations.bytes_max,
            bounds.limit(ResourceBound::PassMemory)
        );
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn fixed_projection_admission_precedes_even_malformed_source() {
        let delivery = size_of::<ReservedNamespaceMeasures<'_, '_, ResourceBounds>>() as u64;
        let minimum = delivery.max(NAMESPACE_MEASURE_PROJECTION_BYTES);
        let limit = minimum - 1;
        let mut bounds = ResourceBounds::default();
        bounds.set_limit(ResourceBound::PassMemory, limit);
        let memory = ScopedMemory::new(&bounds);
        let mut calls = 0;
        let refusal = NamespaceMeasures::with_source(b"{", &memory, |_| {
            calls += 1;
            Ok::<_, std::convert::Infallible>(())
        })
        .unwrap_err();
        assert!(
            matches!(refusal, DerivedError::Bound(ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: actual, attempted }) if actual == limit && attempted == minimum)
        );
        assert_eq!(calls, 0);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn the_complete_header_schema_precedes_the_fixed_fact_consumer() {
        use super::super::namespace_header::NamespaceHeaderSourceError;
        use precision_project_format::StoredRootError;
        use precision_wire_model::SourceModel;
        use std::error::Error;

        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let mut calls = 0;
        let failure = NamespaceMeasures::with_source(br#"{"unknown":1}"#, &memory, |_| {
            calls += 1;
            Ok::<_, std::convert::Infallible>(())
        })
        .unwrap_err();
        let DerivedError::StoredRow(source) = failure else {
            panic!("original header schema refusal required");
        };
        let stage = source.downcast_ref::<StoredRootError<ResourceBoundError, <NamespaceHeader as SourceModel>::Error>>().unwrap();
        assert!(matches!(stage, StoredRootError::Model { .. }));
        let mut cause: &dyn Error = source.as_ref();
        loop {
            if let Some(declaration) = cause.downcast_ref::<NamespaceHeaderSourceError>() {
                assert!(matches!(
                    declaration,
                    NamespaceHeaderSourceError::Unknown { decoded_bytes: 7 }
                ));
                break;
            }
            cause = cause.source().expect("original unknown header field cause");
        }
        assert_eq!(calls, 0);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
