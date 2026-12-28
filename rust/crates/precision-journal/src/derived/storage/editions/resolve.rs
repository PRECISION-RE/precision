use std::ops::{ControlFlow, Range};

use precision_claims::NamespaceId;
use precision_project_format::{StoredObjectObservation, StoredObjectObservationLoan};
use precision_resource_bounds::ResourceAdmission;
use precision_resource_bounds::{MemoryReservation, ScopedMemory};
use precision_store::{
    SnapshotEntries, SnapshotEntryQuery, StoreError, StoreRead, TableName, VisitOutcome,
};

use super::super::cursor::namespace_from_digest;
use super::super::keys::NAMESPACE_KEY_LEN;
use super::super::namespace_measures::{
    AttestationOwnerMeasure, NamespaceMeasures, ProductionDigest, ProductionField,
    ProductionMeasure, ProductionMeasureOutput, ReservedNamespaceMeasures,
};
use super::super::stored_row::row_failure;
use super::ScopedOutcome;
use super::attestation::{self, ReservedAttestationFacts};
use super::control::{
    ControlReferences, CurrentProductionKey, NamespaceControl, ReservedControlReferences,
};
use super::error::{ProductionOwnershipError, SourceResolutionError};
use super::identity::EditionIdentity;
use super::location::{EDITION_KEY_BYTES, EditionKeyError, EditionLocation};
use super::production::{NamespaceProduction, ProductionBinding};
use crate::derived::FamilyTables;
use crate::derived::isolation_buffer::grow_projection_checked;
use crate::schema::FamilyGeneration;
use crate::{DerivedError, JournalError, NamespaceSource};
use precision_binary_model::InputIdentity;

/// Resolved role and envelope integrity facts retaining every fixed-result reservation.
#[derive(Debug)]
pub(in crate::derived::storage) struct ResolvedProductionFacts<
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
> {
    pub(super) location: EditionLocation,
    pub(super) generation: FamilyGeneration,
    pub(super) measures: ReservedNamespaceMeasures<'memory, 'resources, A>,
    pub(super) producing_attestation: Option<InputIdentity>,
    pub(super) recipe: Range<usize>,
    source: NamespaceSource,
    control: ReservedControlReferences<'memory, 'resources, A>,
    memory: &'memory ScopedMemory<'resources, A>,
    _reservation: MemoryReservation<'memory, 'resources, A>,
}

/// The source locator and any confirmed digest proven by the observed-role read.
pub(super) struct ResolvedMetadataSource<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    pub(super) location: EditionLocation,
    pub(super) confirmed: ConfirmedMetadata,
    _reservation: MemoryReservation<'memory, 'resources, A>,
}

pub(super) enum ConfirmedMetadata {
    Proved(Option<InputIdentity>),
    ReadSeparately,
}

/// One validated immutable role, borrowing its logical namespace from the caller.
pub(super) struct ProductionEnvelope<
    'namespace,
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
    M = NamespaceMeasures,
> {
    namespace: &'namespace NamespaceId,
    generation: FamilyGeneration,
    pub(super) measures: ReservedNamespaceMeasures<'memory, 'resources, A, M>,
    binding: ProductionBinding,
    source: NamespaceSource,
    control: ReservedControlReferences<'memory, 'resources, A>,
    memory: &'memory ScopedMemory<'resources, A>,
    reservation: MemoryReservation<'memory, 'resources, A>,
}

/// The selected edition and attestation presence retained by a metadata reader.
pub(super) struct MetadataRole<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    pub(super) edition: EditionIdentity,
    pub(super) has_attestation: bool,
    _reservation: MemoryReservation<'memory, 'resources, A>,
}

impl<A, M> ProductionEnvelope<'_, '_, '_, A, M>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    #[expect(
        clippy::expect_used,
        reason = "an envelope is built only after its source resolved to a role"
    )]
    pub(super) fn edition(&self) -> &EditionIdentity {
        self.control
            .references()
            .edition(self.source)
            .expect("the validated envelope has its selected role")
    }

    pub(super) fn location(&self) -> EditionLocation {
        EditionLocation {
            namespace: *self.namespace,
            edition: *self.edition(),
        }
    }
}

impl<'memory, 'resources, A> ProductionEnvelope<'_, 'memory, 'resources, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    fn admit_owned(&mut self) -> Result<ControlFlow<()>, JournalError> {
        let additional =
            size_of::<ResolvedProductionFacts<'_, '_, A>>().saturating_sub(size_of::<Self>());
        if additional == 0 {
            return Ok(ControlFlow::Continue(()));
        }
        grow_projection_checked(&mut self.reservation, additional as u64)
    }

    fn into_owned(self) -> ResolvedProductionFacts<'memory, 'resources, A> {
        let location = self.location();
        let Self {
            generation,
            measures,
            binding,
            source,
            control,
            memory,
            mut reservation,
            ..
        } = self;
        let released = reservation.shrink(
            size_of::<Self>().saturating_sub(size_of::<ResolvedProductionFacts<'_, '_, A>>())
                as u64,
        );
        debug_assert!(released);
        ResolvedProductionFacts {
            location,
            generation,
            measures,
            producing_attestation: binding.attestation,
            recipe: binding.recipe,
            source,
            control,
            memory,
            _reservation: reservation,
        }
    }
}

impl<'memory, 'resources, A> ResolvedProductionFacts<'memory, 'resources, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    /// Compares the complete retained certificate of this exact resolved role and source.
    ///
    /// # Errors
    /// Original source, ordinal/count, memory, checkpoint or backend refusal.
    pub(super) fn reads_equal(
        &self,
        reader: &(impl StoreRead + ?Sized),
        reads: &precision_claims::ReadCertificate,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), bool>, JournalError> {
        use super::item_key::EditionItemKeyBytes;
        use crate::derived::storage::{ReadComparison, RowKind};

        if precision_wire_model::projection_checkpoint()
            .map_err(DerivedError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let _frame = self
            .memory
            .reserve(
                (size_of::<EditionItemKeyBytes>() + EDITION_KEY_BYTES + size_of::<FamilyTables>())
                    as u64,
            )
            .map_err(Into::<DerivedError>::into)?;
        let key = EditionItemKeyBytes::new(self.location, RowKind::Read, &0_u64.to_be_bytes())
            .map_err(row_failure)?;
        ReadComparison::builder()
            .namespace(self.location.namespace)
            .expected(self.measures.measures().counts.reads)
            .reads(reads)
            .build()
            .compare_in(
                reader,
                FamilyTables::of(self.generation).items()?,
                key.kind_prefix(),
                self.memory,
                checkpoint,
            )
    }

    /// Validates this resolved source under its original account and physical family.
    ///
    /// # Errors
    /// Original item, index, measure, checkpoint or cumulative admission refusal.
    pub(super) fn verify_items(
        &self,
        reader: &(impl StoreRead + ?Sized),
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<
        ControlFlow<(), super::item_measures::ReservedItemMeasures<'memory, 'resources, A>>,
        JournalError,
    > {
        super::item_partition::verify_item_partition(
            reader,
            &FamilyTables::of(self.generation),
            self.location,
            Some(self.measures.measures()),
            &[],
            self.memory,
            checkpoint,
        )
    }
}

impl<A: ResourceAdmission + ?Sized> ResolvedProductionFacts<'_, '_, A> {
    /// Only the observed role can inherit logical current eligibility.
    pub(super) fn current(&self) -> bool {
        self.observed() && self.control.references().current()
    }

    /// The resolved immutable source is the actual observed role.
    pub(super) fn observed(&self) -> bool {
        self.source == NamespaceSource::Observed
    }

    /// The original control names this accepted observed production for both roles.
    pub(super) fn shares_accepted_confirmation(&self) -> bool {
        self.observed()
            && self.measures.measures().read_revision_present
            && self
                .control
                .references()
                .edition(NamespaceSource::Confirmed)
                == Some(&self.location.edition)
    }

    /// Fixed planning facts while complete historical metadata stays in its source.
    pub(in crate::derived::storage) fn planning_facts(
        &self,
    ) -> crate::derived::NamespacePlanningFacts {
        let measures = self.measures.measures();
        crate::derived::NamespacePlanningFacts {
            retention: crate::derived::retention_measure::RetentionMeasure::of_parts(
                measures.counts.claims,
                measures.counts.reads,
                measures.memory,
            ),
            current: self.current(),
        }
    }
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized>
    ResolvedProductionFacts<'memory, 'resources, A>
{
    /// Returns the original logical control once the production facts are consumed.
    pub(super) fn into_control(self) -> ReservedControlReferences<'memory, 'resources, A> {
        self.control
    }

    pub(super) fn into_metadata_source(
        self,
        stable: bool,
    ) -> ResolvedMetadataSource<'memory, 'resources, A> {
        let shared_confirmation = stable && self.shares_accepted_confirmation();
        let Self {
            location,
            measures,
            control,
            _reservation: mut reservation,
            ..
        } = self;
        let confirmed = if stable {
            match control.references().edition(NamespaceSource::Confirmed) {
                None => ConfirmedMetadata::Proved(None),
                Some(_) if shared_confirmation => {
                    ConfirmedMetadata::Proved(Some(measures.content_digest()))
                }
                Some(_) => ConfirmedMetadata::ReadSeparately,
            }
        } else {
            ConfirmedMetadata::ReadSeparately
        };
        drop(control);
        drop(measures);
        // The namespace header consumes only the locator and confirmed digest.
        // The original envelope grant already owns their result storage.
        let available = size_of::<Self>()
            - size_of::<ReservedNamespaceMeasures<'_, '_, A>>()
            - size_of::<ReservedControlReferences<'_, '_, A>>();
        let smaller = size_of::<ResolvedMetadataSource<'_, '_, A>>();
        let retired = reservation.shrink((available - smaller) as u64);
        debug_assert!(retired);
        ResolvedMetadataSource {
            location,
            confirmed,
            _reservation: reservation,
        }
    }
}

/// Resolves explicit role ownership before consuming its original immutable envelope.
///
/// `None` means the confirmed baseline is explicitly unavailable.
///
/// # Errors
/// Original source, missing owner, immutable binding, cumulative admission or backend refusal.
pub(in crate::derived::storage) fn read_production_facts<'memory, 'resources, A>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    namespace: NamespaceId,
    source: NamespaceSource,
    memory: &'memory ScopedMemory<'resources, A>,
) -> Result<ControlFlow<(), Option<ResolvedProductionFacts<'memory, 'resources, A>>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let ControlFlow::Continue(envelope) =
        read_production_envelope(reader, tables, &namespace, source, memory)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    finish_owned_production(envelope, reader, tables)
}

/// Resolves a role of the control already checked in this same stable view.
pub(super) fn read_production_with_control<'memory, 'resources, A>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    target: (&NamespaceId, NamespaceSource),
    memory: &'memory ScopedMemory<'resources, A>,
    control: ReservedControlReferences<'memory, 'resources, A>,
) -> Result<ControlFlow<(), Option<ResolvedProductionFacts<'memory, 'resources, A>>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    debug_assert!(reader.has_stable_read_view());
    let ControlFlow::Continue(input) =
        admit_role_input(memory, size_of::<(&NamespaceId, NamespaceSource)>() as u64)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let envelope = read_production_from_control::<A, NamespaceMeasures>(
        reader, tables, target, memory, control,
    )?;
    drop(input);
    let ControlFlow::Continue(envelope) = envelope else {
        return Ok(ControlFlow::Break(()));
    };
    finish_owned_production(envelope, reader, tables)
}

fn finish_owned_production<'memory, 'resources, A>(
    envelope: Option<ProductionEnvelope<'_, 'memory, 'resources, A>>,
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
) -> Result<ControlFlow<(), Option<ResolvedProductionFacts<'memory, 'resources, A>>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let Some(mut envelope) = envelope else {
        return Ok(ControlFlow::Continue(None));
    };
    if envelope.admit_owned()?.is_break()
        || envelope.validate_attestation(reader, tables)?.is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(Some(envelope.into_owned())))
}

/// Resolves role ownership and the complete immutable envelope before attestation consumption.
pub(super) fn read_production_envelope<'namespace, 'memory, 'resources, A>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    namespace: &'namespace NamespaceId,
    source: NamespaceSource,
    memory: &'memory ScopedMemory<'resources, A>,
) -> Result<
    ControlFlow<(), Option<ProductionEnvelope<'namespace, 'memory, 'resources, A>>>,
    JournalError,
>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    read_projected_production::<A, NamespaceMeasures>(
        reader, tables, namespace, source, memory, None,
    )
}

/// Resolves either complete inventory facts or the verified metadata needed by a stable page.
/// An observed-role probe retires the confirmed read only after canonical Current ownership is proved.
pub(super) fn read_projected_production<'namespace, 'memory, 'resources, A, M>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    namespace: &'namespace NamespaceId,
    source: NamespaceSource,
    memory: &'memory ScopedMemory<'resources, A>,
    confirmed_needed: Option<&mut bool>,
) -> Result<
    ControlFlow<(), Option<ProductionEnvelope<'namespace, 'memory, 'resources, A, M>>>,
    JournalError,
>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    M: ProductionMeasure,
{
    match confirmed_needed {
        Some(confirmed_needed) => {
            debug_assert!(source == NamespaceSource::Observed && reader.has_stable_read_view());
            read_production_selecting_role::<A, M>(
                reader,
                tables,
                namespace,
                memory,
                move |references| {
                    if references.current() {
                        *confirmed_needed = false;
                    }
                    NamespaceSource::Observed
                },
            )
        }
        None => {
            read_production_selecting_role::<A, M>(reader, tables, namespace, memory, move |_| {
                source
            })
        }
    }
}

fn read_production_selecting_role<'namespace, 'memory, 'resources, A, M>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    namespace: &'namespace NamespaceId,
    memory: &'memory ScopedMemory<'resources, A>,
    select: impl FnOnce(&ControlReferences) -> NamespaceSource,
) -> Result<
    ControlFlow<(), Option<ProductionEnvelope<'namespace, 'memory, 'resources, A, M>>>,
    JournalError,
>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    M: ProductionMeasure,
{
    // The selection owns its capture while the control is read. The selected
    // role reuses that space after the original control returns.
    let role_bytes = size_of::<(&NamespaceId, NamespaceSource)>() as u64;
    let selection_bytes = precision_wire_model::checked_workspace_size(
        0,
        &[size_of::<&NamespaceId>(), size_of_val(&select)],
    )
    .map_err(DerivedError::from)?;
    let ControlFlow::Continue(_input) = admit_role_input(memory, role_bytes.max(selection_bytes))?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let ControlFlow::Continue(control) =
        NamespaceControl::read_stored_for_point(reader, tables, namespace, memory)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let source = select(control.references());
    read_production_from_control::<A, M>(reader, tables, (namespace, source), memory, control)
}

fn admit_role_input<'memory, 'resources, A>(
    memory: &'memory ScopedMemory<'resources, A>,
    bytes: u64,
) -> Result<ControlFlow<(), MemoryReservation<'memory, 'resources, A>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let input = memory.reserve(bytes);
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(
        input.map_err(Into::<DerivedError>::into)?,
    ))
}

fn read_production_from_control<'namespace, 'memory, 'resources, A, M>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    (namespace, source): (&'namespace NamespaceId, NamespaceSource),
    memory: &'memory ScopedMemory<'resources, A>,
    control: ReservedControlReferences<'memory, 'resources, A>,
) -> Result<
    ControlFlow<(), Option<ProductionEnvelope<'namespace, 'memory, 'resources, A, M>>>,
    JournalError,
>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    M: ProductionMeasure,
{
    let digest = namespace.identity_ref().digest();
    let current = control.references().current();
    let inert_current = current
        && memory.admission().live_memory_admission_is_passive()
        && memory.admission().local_source_checkpoint_is_inert();
    let snapshot = inert_current.then(|| reader.snapshot_values()).flatten();
    let loaded = if let Some(entries) = snapshot.and_then(precision_store::SnapshotValues::entries)
    {
        read_current_production_row::<A, ReservedNamespaceMeasures<'memory, 'resources, A, M>>(
            entries,
            tables,
            (digest, source),
            memory,
            control,
        )?
    } else if inert_current && snapshot.is_none() && control.can_prepare_key() {
        let ControlFlow::Continue(mut owner) = control
            .into_production_key(digest)
            .map_err(DerivedError::from)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let original = <&[u8; EDITION_KEY_BYTES]>::try_from(owner.key())
            .map_err(|_| DerivedError::UnreportedSourceInspection)?;
        let checked = read_production_row::<
            A,
            ReservedNamespaceMeasures<'memory, 'resources, A, M>,
            _,
        >(reader, tables, original, (source, current), memory)?;
        checked.map_continue(|checked| (checked, owner.into_control()))
    } else {
        let Some(edition) = control.references().edition(source) else {
            return Ok(ControlFlow::Continue(None));
        };
        read_production_row::<A, ReservedNamespaceMeasures<'memory, 'resources, A, M>, _>(
            reader,
            tables,
            (digest, edition.digest()),
            (source, current),
            memory,
        )?
        .map_continue(|checked| (checked, control))
    };
    let ControlFlow::Continue((
        CheckedProductionRow {
            measures,
            binding,
            mut reservation,
        },
        control,
    )) = loaded
    else {
        return Ok(ControlFlow::Break(()));
    };
    let checked_bytes = CheckedProductionRow::<
        A,
        ReservedNamespaceMeasures<'memory, 'resources, A, M>,
    >::RESULT_BYTES;
    let retained_bytes = (size_of::<ProductionEnvelope<'_, '_, '_, A, M>>()
        - size_of::<ReservedNamespaceMeasures<'_, '_, A, M>>()
        - size_of::<ReservedControlReferences<'_, '_, A>>()) as u64;
    if grow_projection_checked(&mut reservation, retained_bytes - checked_bytes)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(Some(ProductionEnvelope {
        namespace,
        generation: tables.generation(),
        measures,
        binding,
        source,
        control,
        memory,
        reservation,
    })))
}

/// Rechecks an original edition before the caller resumes its physical read.
pub(super) fn with_rechecked_original_production<
    'memory,
    'resources,
    A,
    Reader,
    Output,
    const KEY_BYTES: usize,
>(
    reader: &Reader,
    tables: &FamilyTables,
    (namespace, original): (&[u8; NAMESPACE_KEY_LEN], &[u8; KEY_BYTES]),
    source: NamespaceSource,
    memory: &'memory ScopedMemory<'resources, A>,
    verify: impl FnOnce(
        &Reader,
        &FamilyTables,
        &[u8; NAMESPACE_KEY_LEN],
        (NamespaceSource, bool),
        &[u8; KEY_BYTES],
        &'memory ScopedMemory<'resources, A>,
    ) -> Result<ControlFlow<(), Output>, JournalError>,
) -> Result<ControlFlow<(), Output>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    Reader: StoreRead + ?Sized,
{
    let bytes =
        (size_of::<(&[u8; NAMESPACE_KEY_LEN], NamespaceSource)>() + size_of_val(&verify)) as u64;
    let ControlFlow::Continue(mut input) = admit_role_input(memory, bytes)? else {
        return Ok(ControlFlow::Break(()));
    };
    let ControlFlow::Continue(control) =
        NamespaceControl::read_stored_digest(reader, tables, namespace, memory)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    // Both the original physical key and the managed cursor's suffix end
    // with the edition digest. The logical namespace is independently known.
    let original_edition = original
        .last_chunk::<NAMESPACE_KEY_LEN>()
        .ok_or(DerivedError::UnreportedSourceInspection)?;
    let location = || EditionLocation::from_digests(namespace, original_edition);
    let Some(edition) = control.references().edition(source) else {
        return Err(row_failure(ProductionOwnershipError::Unowned {
            location: location(),
        })
        .into());
    };
    if edition.digest() == original_edition {
        let current = control.references().current();
        drop(control);
        drop(input);
        return verify(
            reader,
            tables,
            namespace,
            (source, current),
            original,
            memory,
        );
    }

    drop(verify);
    if grow_projection_checked(&mut input, size_of::<NamespaceId>() as u64)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let namespace = namespace_from_digest(namespace);
    // A changed control still resolves its selected row and attestation
    // before ownership reports the substitution.
    let ControlFlow::Continue(resolved) = read_production_from_control::<A, NamespaceMeasures>(
        reader,
        tables,
        (&namespace, source),
        memory,
        control,
    )?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let ControlFlow::Continue(actual) = finish_owned_production(resolved, reader, tables)? else {
        return Ok(ControlFlow::Break(()));
    };
    let actual = actual.ok_or_else(|| {
        row_failure(ProductionOwnershipError::Unowned {
            location: location(),
        })
    })?;
    Err(row_failure(ProductionOwnershipError::Substitution {
        expected: location(),
        actual: actual.location,
    })
    .into())
}

struct CheckedProductionRow<
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
    M,
    Recipe = Range<usize>,
> {
    measures: M,
    binding: ProductionBinding<Recipe>,
    reservation: MemoryReservation<'memory, 'resources, A>,
}

impl<'memory, 'resources, A, M, Recipe> CheckedProductionRow<'memory, 'resources, A, M, Recipe>
where
    A: ResourceAdmission + ?Sized,
    M: ProductionMeasureOutput<'memory, 'resources, A>,
{
    const RESULT_BYTES: u64 = (size_of::<Self>() - M::SEPARATELY_ADMITTED_BYTES) as u64;
    const BINDING_BYTES: u64 = (size_of::<ProductionBinding<Recipe>>()
        + size_of::<MemoryReservation<'memory, 'resources, A>>())
        as u64;
}

impl<'memory, 'resources, A, M> CheckedProductionRow<'memory, 'resources, A, M>
where
    A: ResourceAdmission + ?Sized,
    M: ProductionMeasureOutput<'memory, 'resources, A>,
{
    fn into_attestation(self) -> CheckedProductionRow<'memory, 'resources, A, M, ()> {
        let Self {
            measures,
            binding,
            mut reservation,
        } = self;
        let binding = binding.into_attestation();
        let retained = CheckedProductionRow::<A, M, ()>::RESULT_BYTES;
        let released = reservation.shrink(Self::RESULT_BYTES - retained);
        debug_assert!(released);
        CheckedProductionRow {
            measures,
            binding,
            reservation,
        }
    }
}

pub(super) trait ProductionRowKey: Copy {
    const ORIGINAL: bool;
    const LOOKUP_BYTES: usize;

    fn original(&self) -> Option<&[u8; EDITION_KEY_BYTES]>;
    fn digests(&self) -> (&[u8; NAMESPACE_KEY_LEN], &[u8; NAMESPACE_KEY_LEN]);

    fn location(&self) -> EditionLocation {
        let (namespace, edition) = self.digests();
        EditionLocation::from_digests(namespace, edition)
    }
}

impl ProductionRowKey for (&[u8; NAMESPACE_KEY_LEN], &[u8; NAMESPACE_KEY_LEN]) {
    const ORIGINAL: bool = false;
    const LOOKUP_BYTES: usize = EDITION_KEY_BYTES + size_of::<&[u8; NAMESPACE_KEY_LEN]>();

    fn original(&self) -> Option<&[u8; EDITION_KEY_BYTES]> {
        None
    }

    fn digests(&self) -> (&[u8; NAMESPACE_KEY_LEN], &[u8; NAMESPACE_KEY_LEN]) {
        *self
    }
}

impl ProductionRowKey for &[u8; EDITION_KEY_BYTES] {
    const ORIGINAL: bool = true;
    const LOOKUP_BYTES: usize = size_of::<Self>();

    fn original(&self) -> Option<&[u8; EDITION_KEY_BYTES]> {
        Some(*self)
    }

    fn digests(&self) -> (&[u8; NAMESPACE_KEY_LEN], &[u8; NAMESPACE_KEY_LEN]) {
        EditionLocation::fixed_key_digests(self)
    }
}

type ObservedProductionFields =
    StoredObjectObservation<{ ProductionField::NAMES.len() }, NamespaceProduction>;
type ProductionResult<M> = Result<ControlFlow<(), (M, ProductionBinding)>, DerivedError>;
type ProductionReadSlot<M> = Option<ProductionRead<ProductionResult<M>>>;

enum ProductionRead<Row> {
    Observing(ObservedProductionFields),
    WrongKey,
    Projected(Row),
}

fn observe_production<'loan, 'memory, 'resources, A: ResourceAdmission + ?Sized, Row>(
    reply: &'loan mut Option<ProductionRead<Row>>,
    frame: &'loan MemoryReservation<'memory, 'resources, A>,
    capacity: usize,
) -> Option<
    StoredObjectObservationLoan<
        'loan,
        'memory,
        'resources,
        A,
        { ProductionField::NAMES.len() },
        NamespaceProduction,
    >,
> {
    *reply = (capacity >= size_of::<ObservedProductionFields>())
        .then(|| ProductionRead::Observing(ObservedProductionFields::default()));
    match reply {
        Some(ProductionRead::Observing(observation)) => {
            observation.in_pending_result(capacity, frame)
        }
        _ => None,
    }
}

fn production_reply_bytes<'memory, 'resources, A, M>() -> usize
where
    A: ResourceAdmission + ?Sized,
    M: ProductionMeasureOutput<'memory, 'resources, A>,
{
    let received = size_of::<Option<ProductionRead<ProductionResult<M>>>>();
    (received - M::SEPARATELY_ADMITTED_BYTES).max(size_of::<Option<DerivedError>>())
}

fn snapshot_projection_bytes<'memory, 'resources, A, M, const RESTORES_CONTROL: bool>(
    frame: &MemoryReservation<'memory, 'resources, A>,
) -> u64
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    M: ProductionMeasureOutput<'memory, 'resources, A>,
{
    let reply = production_reply_bytes::<A, M>() as u64;
    let later = if RESTORES_CONTROL {
        frame
            .retained_bytes()
            .saturating_sub(CurrentProductionRead::<A, M>::delivering_bytes())
    } else {
        0
    };
    reply.saturating_add(later).min(frame.retained_bytes())
}

fn project_borrowed_production<'memory, 'resources, A, M, Key, const RESTORES_CONTROL: bool>(
    bytes: &[u8],
    key: &Key,
    frame: &MemoryReservation<'memory, 'resources, A>,
    reply: &mut Option<ProductionRead<ProductionResult<M>>>,
) -> ProductionResult<M>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    M: ProductionMeasureOutput<'memory, 'resources, A>,
    Key: ProductionRowKey,
{
    // Both minimum checks precede population of the original result.
    let observe = {
        let reply = &mut *reply;
        move || {
            let reply = reply;
            observe_production(reply, frame, production_reply_bytes::<A, M>())
        }
    };
    // Both phases can recover the same unused debit from the guard.
    // No second byte count survives observation.
    let observing = snapshot_projection_bytes::<A, M, RESTORES_CONTROL>(frame)
        .saturating_sub(size_of_val(&observe) as u64);
    let prepared = NamespaceProduction::prepare_snapshot_projected_result::<A, M, _>(
        bytes,
        key,
        frame.workspace(),
        (observing, observe),
    );
    // The prepared row owns its selected coordinates. The original slot
    // becomes vacant before final recipe and byte-identity verification.
    drop(reply.take());
    match prepared {
        Ok(ControlFlow::Continue(prepared)) => {
            NamespaceProduction::finish_snapshot_projected_result(
                prepared,
                frame,
                snapshot_projection_bytes::<A, M, RESTORES_CONTROL>(frame),
            )
        }
        Ok(ControlFlow::Break(())) => Ok(ControlFlow::Break(())),
        Err(source) => Err(source),
    }
}

type CurrentProductionRow<'memory, 'resources, A, M> = (
    CheckedProductionRow<'memory, 'resources, A, M>,
    ReservedControlReferences<'memory, 'resources, A>,
);

struct CurrentProductionRead<'namespace, 'memory, 'resources, A: ResourceAdmission + ?Sized, M> {
    request: Option<(&'namespace [u8; NAMESPACE_KEY_LEN], NamespaceSource)>,
    control: Option<ReservedControlReferences<'memory, 'resources, A>>,
    reply: Option<ProductionRead<ProductionResult<M>>>,
    reservation: MemoryReservation<'memory, 'resources, A>,
}

impl<'memory, 'resources, A, M> CurrentProductionRead<'_, 'memory, 'resources, A, M>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    M: ProductionMeasureOutput<'memory, 'resources, A>,
{
    fn delivering_bytes() -> u64 {
        // Only the stored key, the selected role and the receiving borrow
        // survive selection. The original control payload has retired.
        let delivery = size_of::<(&mut Self, &[u8; EDITION_KEY_BYTES], NamespaceSource, &())>();
        let tag = size_of::<Option<ReservedControlReferences<'_, '_, A>>>()
            - size_of::<ReservedControlReferences<'_, '_, A>>();
        let reply = production_reply_bytes::<A, M>() as u64;
        (delivery + tag) as u64 + reply.max(CheckedProductionRow::<A, M>::RESULT_BYTES)
    }

    fn restoration_debit() -> u64 {
        let occupied = CheckedProductionRow::<A, M>::RESULT_BYTES;
        let vacant = (production_reply_bytes::<A, M>() as u64).saturating_sub(occupied);
        (ReservedControlReferences::<A>::restore_reply_bytes() as u64).saturating_sub(vacant)
    }

    fn project(
        &mut self,
        key: &[u8; EDITION_KEY_BYTES],
        bytes: &[u8],
        source: NamespaceSource,
    ) -> ProductionResult<M> {
        let restore = self.control.is_none();
        let later_workspace = if restore {
            Self::restoration_debit()
        } else {
            0
        };
        let retained = Self::delivering_bytes() + later_workspace;
        let retired = self.reservation.retained_bytes() - retained;
        let released = self.reservation.shrink(retired);
        debug_assert!(released);
        let ControlFlow::Continue((measures, binding)) =
            project_borrowed_production::<A, M, _, true>(
                bytes,
                &key,
                &self.reservation,
                &mut self.reply,
            )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if !measures.measures().read_revision_present() {
            drop((binding, measures));
            return Err(unaccepted_source(source, key.location()));
        }
        if restore {
            let restored = match ReservedControlReferences::restore_current(
                self.reservation.workspace(),
                key.digests().1,
            ) {
                Ok(ControlFlow::Continue(control)) => control,
                Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
                Err(source) => {
                    drop((binding, measures));
                    return Err(source.into());
                }
            };
            self.control = Some(restored);
        }
        Ok(ControlFlow::Continue((measures, binding)))
    }

    fn finish(
        self,
    ) -> Result<ControlFlow<(), CurrentProductionRow<'memory, 'resources, A, M>>, JournalError>
    {
        let Self {
            request,
            control,
            reply,
            mut reservation,
        } = self;
        let result = match reply {
            Some(ProductionRead::Projected(result)) => result?,
            other => {
                let (namespace, source) =
                    request.ok_or(DerivedError::UnreportedSourceInspection)?;
                let control = control.ok_or(DerivedError::UnreportedSourceInspection)?;
                let edition = control
                    .references()
                    .edition(source)
                    .ok_or(DerivedError::UnreportedSourceInspection)?;
                let location = EditionLocation::from_digests(namespace, edition.digest());
                let cause = if matches!(other, Some(ProductionRead::WrongKey)) {
                    SourceResolutionError::ProductionKey { location }
                } else {
                    SourceResolutionError::MissingProduction { location }
                };
                return Err(row_failure(cause).into());
            }
        };
        let ControlFlow::Continue((measures, binding)) = result else {
            return Ok(ControlFlow::Break(()));
        };
        let control = control.ok_or(DerivedError::UnreportedSourceInspection)?;
        let checked = CheckedProductionRow::<A, M>::RESULT_BYTES;
        let released = reservation.shrink(reservation.retained_bytes() - checked);
        debug_assert!(released);
        Ok(ControlFlow::Continue((
            CheckedProductionRow {
                measures,
                binding,
                reservation,
            },
            control,
        )))
    }
}

impl<'memory, 'resources, A, M> SnapshotEntryQuery
    for CurrentProductionRead<'_, 'memory, 'resources, A, M>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    M: ProductionMeasureOutput<'memory, 'resources, A>,
{
    fn with_key(&mut self, lookup: &mut dyn FnMut(&[u8])) {
        if let Some((namespace, _)) = self.request
            && let Some(control) = &self.control
            && let Some(edition) = control.references().edition(NamespaceSource::Observed)
        {
            EditionLocation::with_lookup_key(namespace, edition.digest(), None, |key| lookup(key));
        }
    }

    fn found(&mut self, actual_key: &[u8], bytes: &[u8]) {
        let Some((namespace, source)) = self.request else {
            self.reply = Some(ProductionRead::Projected(Err(
                DerivedError::UnreportedSourceInspection,
            )));
            return;
        };
        let matching = <&[u8; EDITION_KEY_BYTES]>::try_from(actual_key)
            .ok()
            .filter(|key| {
                let (stored_namespace, stored_edition) = key.digests();
                stored_namespace == namespace
                    && self
                        .control
                        .as_ref()
                        .and_then(|control| control.references().edition(NamespaceSource::Observed))
                        .is_some_and(|edition| edition.digest() == stored_edition)
            });
        let Some(key) = matching else {
            self.reply = Some(ProductionRead::WrongKey);
            return;
        };
        // The stored key can replace the logical control. Reserve the raw
        // restoration reply from that same debit before retiring the facts.
        // Providers with a larger refusal keep their original guard.
        self.request = None;
        let restoring = Self::restoration_debit();
        let vacant_reply = production_reply_bytes::<A, M>() as u64;
        if self.control.as_ref().is_some_and(|control| {
            control.can_lend_restoration(&self.reservation, restoring, vacant_reply)
        }) && let Some(control) = self.control.take()
        {
            match control.retire_for_restoration(&mut self.reservation, restoring, vacant_reply) {
                Ok(ControlFlow::Continue(())) => {}
                Ok(ControlFlow::Break(())) => {
                    self.reply = Some(ProductionRead::Projected(Ok(ControlFlow::Break(()))));
                    return;
                }
                Err(source) => {
                    self.reply = Some(ProductionRead::Projected(Err(source.into())));
                    return;
                }
            }
        }
        let reply = self.project(key, bytes, source);
        self.reply = Some(ProductionRead::Projected(reply));
    }
}

fn read_current_production_row<'memory, 'resources, A, M>(
    entries: &dyn SnapshotEntries,
    tables: &FamilyTables,
    request: (&[u8; NAMESPACE_KEY_LEN], NamespaceSource),
    memory: &'memory ScopedMemory<'resources, A>,
    control: ReservedControlReferences<'memory, 'resources, A>,
) -> Result<ControlFlow<(), CurrentProductionRow<'memory, 'resources, A, M>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    M: ProductionMeasureOutput<'memory, 'resources, A>,
{
    let request_capture = size_of_val(&request);
    let lookup = EDITION_KEY_BYTES
        + request_capture
        + size_of::<(&dyn SnapshotEntries, &mut dyn SnapshotEntryQuery)>()
        + size_of::<Result<(), StoreError>>();
    let starting = (lookup as u64).max(CurrentProductionRead::<A, M>::delivering_bytes());
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let tentative =
        match precision_wire_model::projection_checkpoint_after(memory.reserve(starting)) {
            Ok(ControlFlow::Continue(tentative)) => tentative,
            Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
            Err(source) => return Err(DerivedError::from(source).into()),
        };
    let mut query = CurrentProductionRead::<A, M> {
        request: Some(request),
        control: Some(control),
        reply: None,
        reservation: tentative.map_err(Into::<DerivedError>::into)?,
    };
    entries.visit_entry_with_key(tables.namespaces()?, &mut query)?;
    query.finish()
}

fn read_production_row<'memory, 'resources, A, M, Key>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    key: Key,
    (source, current): (NamespaceSource, bool),
    memory: &'memory ScopedMemory<'resources, A>,
) -> Result<ControlFlow<(), CheckedProductionRow<'memory, 'resources, A, M>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    M: ProductionMeasureOutput<'memory, 'resources, A>,
    Key: ProductionRowKey,
{
    // The logical control owns the selected edition. Its decoder never holds
    // the physical key or the destination for the later production read.
    let handoff = production_reply_bytes::<A, M>();
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let snapshot = reader.snapshot_values();
    let staged = snapshot.is_none()
        && memory.admission().live_memory_admission_is_passive()
        && memory.admission().local_source_checkpoint_is_inert();
    let fallback = if Key::ORIGINAL && snapshot.is_none() && !staged {
        size_of::<&[u8; NAMESPACE_KEY_LEN]>()
    } else {
        0
    };
    let key_bytes = Key::LOOKUP_BYTES + fallback;
    let mut pending_key = (snapshot.is_some() && !Key::ORIGINAL).then(|| key.digests());
    let mut supply_key = |lookup: &mut dyn FnMut(&[u8])| {
        if let Some((namespace, edition)) = pending_key.take() {
            EditionLocation::with_lookup_key(namespace, edition, None, |key| lookup(key));
        }
    };
    let (lookup_bytes, projection_bytes) = production_lookup_bytes::<Key>(
        key_bytes,
        handoff,
        snapshot.as_ref().map(|_| size_of_val(&snapshot)),
        size_of_val(&supply_key),
    );
    let checked_bytes = CheckedProductionRow::<A, M>::RESULT_BYTES;
    let projection_bytes = (projection_bytes as u64).max(checked_bytes);
    let resolution_bytes = (lookup_bytes as u64).max(projection_bytes);
    let temporary = memory.reserve(resolution_bytes);
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let mut temporary = temporary.map_err(Into::<DerivedError>::into)?;
    let mut measures = None;
    let table = tables.namespaces()?;
    let visited = if let Some(snapshot) = snapshot {
        let retired = resolution_bytes - projection_bytes;
        let mut consume = |bytes: &[u8]| {
            let released = temporary.shrink(retired);
            debug_assert!(released);
            // The point lookup retains its original key until the backend
            // returns. Projection and identity verification borrow it.
            let projected = project_borrowed_production::<A, M, _, false>(
                bytes,
                &key,
                &temporary,
                &mut measures,
            );
            measures = Some(ProductionRead::Projected(projected));
        };
        match key.original() {
            Some(key) => snapshot.visit_value(table, key, &mut consume),
            None => snapshot.visit_value_with_key(table, &mut supply_key, &mut consume),
        }
    } else if staged && let Some(original) = key.original() {
        visit_requested_production(
            reader,
            table,
            original,
            &mut measures,
            |original, bytes, reply| {
                project_borrowed_production::<A, M, _, false>(bytes, original, &temporary, reply)
            },
        )
    } else {
        let (namespace, edition) = key.digests();
        EditionLocation::with_lookup_key(namespace, edition, key.original(), |key| {
            visit_requested_production(reader, table, key, &mut measures, |key, bytes, reply| {
                if staged {
                    project_borrowed_production::<A, M, _, false>(bytes, key, &temporary, reply)
                } else {
                    NamespaceProduction::read_projected_result::<A, M>(
                        bytes,
                        namespace,
                        edition,
                        memory,
                        (0, || None),
                    )
                }
            })
        })
    };
    finish_production_row(key, (source, current), temporary, measures, visited)
}

/// Preserves the first cause from the visitor before consulting the backend reply.
fn finish_production_row<'memory, 'resources, A, M>(
    key: impl ProductionRowKey,
    (source, current): (NamespaceSource, bool),
    mut temporary: MemoryReservation<'memory, 'resources, A>,
    measures: ProductionReadSlot<M>,
    visited: Result<(), StoreError>,
) -> Result<ControlFlow<(), CheckedProductionRow<'memory, 'resources, A, M>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    M: ProductionMeasureOutput<'memory, 'resources, A>,
{
    let result = match measures {
        Some(ProductionRead::Projected(result)) => result?,
        Some(ProductionRead::WrongKey) => {
            // The lookup key's workspace is now available for the exact diagnostic.
            return Err(row_failure(SourceResolutionError::ProductionKey {
                location: key.location(),
            })
            .into());
        }
        Some(ProductionRead::Observing(_)) | None => {
            visited?;
            return Err(row_failure(SourceResolutionError::MissingProduction {
                location: key.location(),
            })
            .into());
        }
    };
    let ControlFlow::Continue((measures, binding)) = result else {
        return Ok(ControlFlow::Break(()));
    };
    visited?;
    require_accepted(
        source,
        current,
        measures.measures().read_revision_present(),
        || key.location(),
    )?;
    // The original lookup receipt keeps the binding across the typed handoff.
    let checked_bytes = CheckedProductionRow::<A, M>::RESULT_BYTES;
    let released = temporary.shrink(temporary.retained_bytes() - checked_bytes);
    debug_assert!(released);
    Ok(ControlFlow::Continue(CheckedProductionRow {
        measures,
        binding,
        reservation: temporary,
    }))
}

fn production_lookup_bytes<Key: ProductionRowKey>(
    key_bytes: usize,
    handoff: usize,
    snapshot_bytes: Option<usize>,
    supplier_bytes: usize,
) -> (usize, usize) {
    if let Some(snapshot_bytes) = snapshot_bytes {
        let (supplier, retired_key) = if Key::ORIGINAL {
            (0, 0)
        } else {
            let supplied =
                size_of::<Option<(&[u8; NAMESPACE_KEY_LEN], &[u8; NAMESPACE_KEY_LEN])>>();
            (supplier_bytes + supplied, EDITION_KEY_BYTES + supplied)
        };
        let scope = snapshot_bytes + supplier;
        // The supplier returns before the snapshot delivers the row. An
        // original key remains borrowed outside this operation. In the
        // synthesized case the supplier had consumed its two input borrows.
        // On row delivery only the backend receiver remains live. The
        // caller's dynamic dispatch has already selected the point read.
        let retired_dispatch = snapshot_bytes - size_of::<&()>();
        let lookup_context = key_bytes + scope;
        (
            lookup_context + size_of::<Result<(), StoreError>>(),
            lookup_context - retired_key - retired_dispatch + handoff,
        )
    } else {
        let combined = key_bytes + handoff + size_of::<Result<VisitOutcome, StoreError>>();
        (combined, combined)
    }
}

fn visit_requested_production<M>(
    reader: &(impl StoreRead + ?Sized),
    table: TableName<'_>,
    requested: &[u8; EDITION_KEY_BYTES],
    reply: &mut ProductionReadSlot<M>,
    mut project: impl FnMut(
        &&[u8; EDITION_KEY_BYTES],
        &[u8],
        &mut ProductionReadSlot<M>,
    ) -> ProductionResult<M>,
) -> Result<(), StoreError> {
    reader
        .visit(table, requested, &mut |actual, bytes| {
            if actual != requested {
                *reply = Some(ProductionRead::WrongKey);
                return ControlFlow::Break(());
            }
            let projected = project(&requested, bytes, reply);
            let stopped = !matches!(&projected, Ok(ControlFlow::Continue(_)));
            *reply = Some(ProductionRead::Projected(projected));
            if stopped {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        })
        .map(|_| ())
}

fn require_accepted(
    source: NamespaceSource,
    current: bool,
    accepted: bool,
    location: impl FnOnce() -> EditionLocation,
) -> Result<(), DerivedError> {
    if !accepted && (current || source == NamespaceSource::Confirmed) {
        return Err(unaccepted_source(source, location()));
    }
    Ok(())
}

fn unaccepted_source(source: NamespaceSource, location: EditionLocation) -> DerivedError {
    row_failure(match source {
        NamespaceSource::Observed => SourceResolutionError::UnacceptedCurrent { location },
        NamespaceSource::Confirmed => SourceResolutionError::UnacceptedConfirmed { location },
    })
}

/// An exact attestation extent and its transferred lookup reservation.
pub(super) type HeldAttestation<'memory, 'resources, A> =
    (ScopedOutcome, MemoryReservation<'memory, 'resources, A>);

/// Validates an exact attestation after the immutable view has verified its logical role.
pub(super) fn verify_original_attestation<'memory, 'resources, A>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    namespace: &[u8; NAMESPACE_KEY_LEN],
    role: (NamespaceSource, bool),
    original_key: &[u8; EDITION_KEY_BYTES],
    memory: &'memory ScopedMemory<'resources, A>,
) -> Result<ControlFlow<(), Option<HeldAttestation<'memory, 'resources, A>>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let ControlFlow::Continue(CheckedProductionRow {
        measures: _,
        binding,
        mut reservation,
    }) = read_original_production_row::<A, AttestationOwnerMeasure>(
        reader,
        tables,
        namespace,
        role,
        original_key,
        memory,
    )?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let retired_measure = CheckedProductionRow::<A, AttestationOwnerMeasure, ()>::RESULT_BYTES
        - CheckedProductionRow::<A, AttestationOwnerMeasure, ()>::BINDING_BYTES;
    let released = reservation.shrink(retired_measure);
    debug_assert!(released);
    let (namespace, edition) = EditionLocation::key_digests(original_key).map_err(row_failure)?;
    validate_attestation_row(
        reader,
        tables,
        (namespace, edition, tables.generation()),
        &binding,
        memory,
        Some(original_key),
    )
}

/// Reads the fixed measures of an exact production without building an owned envelope.
pub(super) fn measure_original_production<'memory, 'resources, A, M>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    namespace: &[u8; NAMESPACE_KEY_LEN],
    role: (NamespaceSource, bool),
    original_key: &[u8; EDITION_KEY_BYTES],
    memory: &'memory ScopedMemory<'resources, A>,
) -> Result<ControlFlow<(), ReservedNamespaceMeasures<'memory, 'resources, A, M>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    M: ProductionDigest,
{
    let ControlFlow::Continue(row) = read_original_production_row::<
        A,
        ReservedNamespaceMeasures<'memory, 'resources, A, M>,
    >(reader, tables, namespace, role, original_key, memory)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let (prefix, edition) = EditionLocation::key_digests(original_key).map_err(row_failure)?;
    match validate_attestation_row(
        reader,
        tables,
        (prefix, edition, tables.generation()),
        &row.binding,
        memory,
        Some(original_key),
    )? {
        ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
        ControlFlow::Continue(None) => Ok(ControlFlow::Continue(row.measures)),
        ControlFlow::Continue(Some((scope, _held))) => Err(DerivedError::NamespaceUnverified {
            outcome: scope.with_namespace(namespace_from_digest(prefix)),
        }
        .into()),
    }
}

fn read_original_production_row<'memory, 'resources, A, M>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    namespace: &[u8; NAMESPACE_KEY_LEN],
    role: (NamespaceSource, bool),
    original_key: &[u8; EDITION_KEY_BYTES],
    memory: &'memory ScopedMemory<'resources, A>,
) -> Result<ControlFlow<(), CheckedProductionRow<'memory, 'resources, A, M, ()>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    M: ProductionMeasureOutput<'memory, 'resources, A>,
{
    let role_bytes = size_of::<(&[u8; NAMESPACE_KEY_LEN], NamespaceSource, bool)>() as u64;
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let input = memory.reserve(role_bytes);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let mut input = input.map_err(Into::<DerivedError>::into)?;
    let (_, edition) = EditionLocation::key_digests(original_key).map_err(row_failure)?;
    EditionLocation::require_key_digest(namespace, edition, original_key).map_err(row_failure)?;
    let released = input.shrink(role_bytes - size_of::<(NamespaceSource, bool)>() as u64);
    debug_assert!(released);
    read_production_row::<A, M, _>(reader, tables, original_key, role, memory)
        .map(|outcome| outcome.map_continue(CheckedProductionRow::into_attestation))
}

impl<'memory, 'resources, A, M> ProductionEnvelope<'_, 'memory, 'resources, A, M>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    M: ProductionMeasure,
{
    /// Validates the exact producing attestation and actual recipe resource membership.
    pub(super) fn validate_attestation(
        &self,
        reader: &(impl StoreRead + ?Sized),
        tables: &FamilyTables,
    ) -> Result<ControlFlow<()>, JournalError> {
        match validate_attestation_row(
            reader,
            tables,
            (
                self.namespace.identity_ref().digest(),
                self.edition().digest(),
                self.generation,
            ),
            &self.binding,
            self.memory,
            None,
        )? {
            ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
            ControlFlow::Continue(None) => Ok(ControlFlow::Continue(())),
            ControlFlow::Continue(Some((scope, _held))) => Err(DerivedError::NamespaceUnverified {
                outcome: scope.with_namespace(*self.namespace),
            }
            .into()),
        }
    }

    pub(super) fn has_producing_attestation(&self) -> bool {
        self.binding.attestation.is_some()
    }

    #[expect(
        clippy::expect_used,
        reason = "an envelope is built only after its source resolved to a role"
    )]
    pub(super) fn into_metadata_role(self) -> MetadataRole<'memory, 'resources, A> {
        let Self {
            binding: ProductionBinding { attestation, .. },
            measures,
            control,
            source,
            mut reservation,
            ..
        } = self;
        let has_attestation = attestation.is_some();
        drop(measures);
        let edition = *control
            .references()
            .edition(source)
            .expect("the validated envelope has its selected role");
        drop(control);
        let retained = size_of::<MetadataRole<'_, '_, A>>() as u64;
        let retired = reservation.shrink(reservation.retained_bytes() - retained);
        debug_assert!(retired);
        MetadataRole {
            edition,
            has_attestation,
            _reservation: reservation,
        }
    }
}

/// Binds the current role in the original snapshot to its canonical production
/// and exact attestation, without retaining its complete control envelope.
pub(super) fn read_current_metadata_role<'memory, 'resources, A>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    namespace: &NamespaceId,
    source: NamespaceSource,
    owner: &CurrentProductionKey<'_>,
    memory: &'memory ScopedMemory<'resources, A>,
) -> Result<ControlFlow<(), MetadataRole<'memory, 'resources, A>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let key = owner.key();
    let (prefix, edition) = EditionLocation::key_digests(key).map_err(row_failure)?;
    let ControlFlow::Continue(checked) = read_production_row::<A, AttestationOwnerMeasure, _>(
        reader,
        tables,
        key,
        (source, true),
        memory,
    )?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let checked = checked.into_attestation();
    match validate_attestation_row(
        reader,
        tables,
        (prefix, edition, tables.generation()),
        &checked.binding,
        memory,
        Some(key),
    )? {
        ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
        ControlFlow::Continue(Some((scope, _held))) => {
            return Err(DerivedError::NamespaceUnverified {
                outcome: scope.with_namespace(*namespace),
            }
            .into());
        }
        ControlFlow::Continue(None) => {}
    }
    let CheckedProductionRow {
        binding,
        mut reservation,
        ..
    } = checked;
    let has_attestation = binding.attestation.is_some();
    let metadata_bytes = size_of::<MetadataRole<'_, '_, A>>() as u64;
    if metadata_bytes > reservation.retained_bytes() {
        let additional = metadata_bytes - reservation.retained_bytes();
        if grow_projection_checked(&mut reservation, additional)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
    } else {
        let released = reservation.shrink(reservation.retained_bytes() - metadata_bytes);
        debug_assert!(released);
    }
    let edition = EditionIdentity::new(InputIdentity::from_digest(*edition));
    Ok(ControlFlow::Continue(MetadataRole {
        edition,
        has_attestation,
        _reservation: reservation,
    }))
}

impl<A, M> ProductionEnvelope<'_, '_, '_, A, M>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    M: ProductionDigest,
{
    /// Whether metadata still needs an independently accepted confirmed source.
    pub(super) fn needs_confirmed_metadata(&self) -> bool {
        self.control
            .references()
            .edition(NamespaceSource::Confirmed)
            .is_some_and(|confirmed| {
                confirmed != self.edition() || !self.measures.measures().read_revision_present()
            })
    }

    /// The digest of the confirmed payload when the observed proof establishes it.
    pub(super) fn confirmed_metadata(&self) -> ConfirmedMetadata {
        match self
            .control
            .references()
            .edition(NamespaceSource::Confirmed)
        {
            None => ConfirmedMetadata::Proved(None),
            Some(_) if self.needs_confirmed_metadata() => ConfirmedMetadata::ReadSeparately,
            Some(_) => ConfirmedMetadata::Proved(Some(self.content_digest())),
        }
    }

    pub(super) fn content_digest(&self) -> InputIdentity {
        self.measures.measures().content_digest()
    }

    /// Validates control/production/attestation key ownership without copying their values.
    pub(super) fn verify_namespace_keys(
        &self,
        reader: &(impl StoreRead + ?Sized),
        tables: &FamilyTables,
    ) -> Result<(), JournalError> {
        require_family(self.generation, tables)?;
        verify_namespace_keys(
            reader,
            tables,
            self.namespace,
            self.control.references(),
            self.memory,
        )
    }
}

fn validate_attestation_row<'memory, 'resources, A, Recipe>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    (prefix, edition, generation): (
        &[u8; NAMESPACE_KEY_LEN],
        &[u8; NAMESPACE_KEY_LEN],
        FamilyGeneration,
    ),
    binding: &ProductionBinding<Recipe>,
    memory: &'memory ScopedMemory<'resources, A>,
    original_key: Option<&[u8; EDITION_KEY_BYTES]>,
) -> Result<ControlFlow<(), Option<HeldAttestation<'memory, 'resources, A>>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    require_family(generation, tables)?;
    if let Some(key) = original_key {
        EditionLocation::require_key_digest(prefix, edition, key).map_err(row_failure)?;
    }
    let (scratch_bytes, overlap_bytes, handoff) = attestation_lookup_bytes::<A>(original_key);
    let mut frame = memory
        .reserve((scratch_bytes + handoff) as u64)
        .map_err(Into::<DerivedError>::into)?;
    let mut capacity = None;
    let table = tables.attestations()?;
    let visited = EditionLocation::with_lookup_key(prefix, edition, original_key, |key| {
        reader.visit(table, key, &mut |actual_key, bytes| {
            capacity = Some((|| {
                if actual_key != key {
                    EditionLocation::require_key_digest(prefix, edition, actual_key)
                        .map_err(row_failure)?;
                }
                let expected = binding.attestation.as_ref().ok_or_else(|| {
                    row_failure(SourceResolutionError::UnexpectedAttestation {
                        location: EditionLocation::from_digests(prefix, edition),
                    })
                })?;
                match attestation::check_extent((actual_key, bytes), memory)? {
                    ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
                    ControlFlow::Continue(Some(scope)) => {
                        return Ok(ControlFlow::Continue(AttestationRead::Held(scope)));
                    }
                    ControlFlow::Continue(None) => {}
                }
                let owner = super::super::stored_row::AttestationSourceOwner {
                    namespace: prefix,
                    generation,
                };
                attestation::read_source(
                    bytes,
                    expected,
                    memory,
                    Some(owner),
                    Some((&mut frame, handoff)),
                )
                .map(|read| read.map_continue(AttestationRead::Verified))
            })());
            if matches!(
                &capacity,
                Some(Ok(ControlFlow::Continue(AttestationRead::Verified(_))))
            ) {
                ControlFlow::Continue(())
            } else {
                ControlFlow::Break(())
            }
        })
    });
    let capacity = if let Some(capacity) = capacity {
        match capacity? {
            ControlFlow::Continue(AttestationRead::Verified(capacity)) => capacity,
            ControlFlow::Continue(AttestationRead::Held(scope)) => {
                // Transfer the original handoff after the exact extent was selected.
                // The native point lookup no longer owns a source key or a callback.
                let payload = size_of::<ScopedOutcome>() as u64;
                let released = frame.shrink(frame.retained_bytes() - payload);
                debug_assert!(released);
                return Ok(ControlFlow::Continue(Some((scope, frame))));
            }
            ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
        }
    } else {
        visited?;
        if binding.attestation.is_some() {
            return Err(
                DerivedError::from(crate::derived::DerivedAttestationError::Missing {
                    namespace: namespace_from_digest(prefix),
                })
                .into(),
            );
        }
        return Ok(ControlFlow::Continue(None));
    };
    visited?;
    // The backend has finished with the physical key and its source owner.
    let released = frame.shrink((scratch_bytes - overlap_bytes) as u64);
    debug_assert!(released);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    if let Some(bound) = capacity.first_overlap(binding.identity_bounds) {
        return Err(
            DerivedError::from(crate::derived::DerivedAttestationError::IdentityOverlap {
                namespace: namespace_from_digest(prefix),
                bound,
            })
            .into(),
        );
    }
    Ok(ControlFlow::Continue(None))
}

enum AttestationRead<Facts> {
    Verified(Facts),
    Held(ScopedOutcome),
}

fn attestation_lookup_bytes<A: ResourceAdmission + ?Sized>(
    original_key: Option<&[u8; EDITION_KEY_BYTES]>,
) -> (usize, usize, usize) {
    let key_bytes = EditionLocation::key_workspace_bytes(original_key);
    let lookup_bytes = key_bytes
        + size_of::<Option<super::super::stored_row::AttestationSourceOwner<'_>>>()
            .max(size_of::<EditionKeyError>().max(size_of::<EditionLocation>()));
    let overlap_bytes = size_of::<(
        &[u8; NAMESPACE_KEY_LEN],
        Option<precision_resource_bounds::ResourceBound>,
    )>();
    let backend_bytes = size_of::<Result<VisitOutcome, StoreError>>();
    let scratch_bytes = lookup_bytes
        .max(overlap_bytes)
        .max(key_bytes + backend_bytes);
    let received = size_of::<
        Option<
            Result<
                ControlFlow<(), AttestationRead<ReservedAttestationFacts<'_, '_, A>>>,
                DerivedError,
            >,
        >,
    >();
    let reserved = size_of::<ReservedAttestationFacts<'_, '_, A>>();
    let handoff = (received - reserved)
        .max(size_of::<Option<DerivedError>>())
        .max(size_of::<Option<ScopedOutcome>>());
    (scratch_bytes, overlap_bytes, handoff)
}

impl<A> ResolvedProductionFacts<'_, '_, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    pub(super) fn verify_namespace_keys(
        &self,
        reader: &(impl StoreRead + ?Sized),
        tables: &FamilyTables,
    ) -> Result<(), JournalError> {
        require_family(self.generation, tables)?;
        verify_namespace_keys(
            reader,
            tables,
            &self.location.namespace,
            self.control.references(),
            self.memory,
        )
    }
}

fn verify_namespace_keys<A>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    namespace: &NamespaceId,
    references: &ControlReferences,
    memory: &ScopedMemory<'_, A>,
) -> Result<(), JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let prefix = namespace.identity_ref().digest();
    let _frame = memory
        .reserve(
            (size_of::<&[u8; NAMESPACE_KEY_LEN]>()
                + size_of::<&ControlReferences>()
                + size_of::<EditionLocation>()) as u64,
        )
        .map_err(Into::<DerivedError>::into)?;
    for (table, control_allowed) in [
        (tables.namespaces()?, true),
        (tables.attestations()?, false),
    ] {
        crate::derived::storage::traversal::visit_prefix_shapes(
            reader,
            table,
            prefix,
            |key, _| {
                if control_allowed && key == prefix {
                    return Ok(());
                }
                let (namespace, edition) =
                    EditionLocation::key_digests(key).map_err(row_failure)?;
                if namespace != prefix || !references.owns_digest(edition) {
                    let location = EditionLocation::from_key(key).map_err(row_failure)?;
                    return Err(
                        row_failure(super::ownership::ProductionOwnershipError::Unowned {
                            location,
                        })
                        .into(),
                    );
                }
                Ok(())
            },
        )?;
    }
    Ok(())
}

fn require_family(generation: FamilyGeneration, tables: &FamilyTables) -> Result<(), JournalError> {
    if tables.generation() != generation {
        return Err(row_failure(SourceResolutionError::Family {
            expected: generation,
            actual: tables.generation(),
        })
        .into());
    }
    Ok(())
}

#[cfg(test)]
mod fixed_point_tests;

#[cfg(test)]
mod tests {
    use super::super::tests::production_fixture::production;
    use super::*;
    use crate::{NamespaceState, PendingCause};
    use precision_binary_model::InputIdentity;
    use precision_project_format::encode_record;
    use precision_resource_bounds::ResourceBounds;
    use precision_store::{Store, StoreWriter};
    use precision_store_redb::RedbStore;

    use super::super::tests::resolved_fixture::{Fixture, fixture};

    #[test]
    fn canonical_control_establishes_role_alias_before_a_missing_production() {
        use crate::derived::storage::namespace_measures::NamespaceMetadataMeasures;

        for coincident in [true, false] {
            let fixture = fixture(0, coincident);
            let mut writer = fixture.store.write().unwrap();
            writer
                .delete(
                    fixture.tables.namespaces().unwrap(),
                    &fixture.observed.key(),
                )
                .unwrap();
            writer.commit().unwrap();
            let reader = fixture.store.read().unwrap();
            let bounds = ResourceBounds::default();
            let memory = ScopedMemory::new(&bounds);
            let mut confirmed_needed = true;
            let failure = read_projected_production::<_, NamespaceMetadataMeasures>(
                &reader,
                &fixture.tables,
                &fixture.observed.namespace,
                NamespaceSource::Observed,
                &memory,
                Some(&mut confirmed_needed),
            )
            .err()
            .expect("missing immutable production");
            let JournalError::Derived(DerivedError::StoredRow(cause)) = failure else {
                panic!("unexpected source refusal: {failure:?}");
            };
            assert!(matches!(cause.downcast_ref::<SourceResolutionError>(),
                Some(SourceResolutionError::MissingProduction { location }) if *location == fixture.observed));
            assert_eq!(confirmed_needed, !coincident);
            assert_eq!(memory.retained_bytes(), 0);
        }
    }

    /// Replaces the stored control of `namespace`.
    fn put_control(
        store: &RedbStore,
        tables: &FamilyTables,
        namespace: NamespaceId,
        control: &NamespaceControl,
    ) {
        let mut writer = store.write().unwrap();
        writer
            .put(
                tables.namespaces().unwrap(),
                namespace.identity().digest(),
                &encode_record(control).unwrap(),
            )
            .unwrap();
        writer.commit().unwrap();
    }

    /// A production that no confirmed read revision and no item row belong to.
    fn production_without_rows() -> NamespaceProduction {
        let mut pending = production(0);
        pending.read_revision = None;
        pending.mapping = None;
        pending.evidence = None;
        pending.producing_attestation = None;
        pending.bytes = 0;
        pending.memory = 0;
        pending.counts = crate::derived::storage::kind_counts::KindCounts::default();
        pending.content_digest =
            crate::derived::storage::namespace_rows::RowsDigest::new().finish();
        pending
    }

    fn assert_unaccepted_confirmed(refusal: &JournalError, location: EditionLocation) {
        let JournalError::Derived(DerivedError::StoredRow(cause)) = refusal else {
            panic!("unexpected source refusal: {refusal:?}");
        };
        assert!(matches!(cause.downcast_ref::<SourceResolutionError>(),
            Some(SourceResolutionError::UnacceptedConfirmed { location: actual }) if *actual == location));
    }

    #[test]
    fn pending_observed_metadata_cannot_be_presented_as_an_accepted_confirmed_source() {
        let directory = tempfile::tempdir().unwrap();
        let store = RedbStore::open(&directory.path().join("pending-source.redb")).unwrap();
        let tables = FamilyTables::of(FamilyGeneration::FIRST);
        let pending = production_without_rows();
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let location = EditionLocation {
            namespace: pending.namespace,
            edition: pending.identity_in(&memory).unwrap(),
        };
        let mut control = NamespaceControl {
            observed: location.edition,
            confirmed: None,
            state: NamespaceState::Pending {
                cause: PendingCause::ReconstructionRequired,
            },
        };
        let mut writer = store.write().unwrap();
        writer
            .put(
                tables.namespaces().unwrap(),
                &location.key(),
                &encode_record(&pending).unwrap(),
            )
            .unwrap();
        writer.commit().unwrap();
        put_control(&store, &tables, pending.namespace, &control);
        {
            let reader = store.read().unwrap();
            let ControlFlow::Continue(Some(observed)) = read_production_facts(
                &reader,
                &tables,
                pending.namespace,
                NamespaceSource::Observed,
                &memory,
            )
            .unwrap() else {
                panic!("expected observed facts without a stop")
            };
            assert!(!observed.measures.measures().read_revision_present);
            assert!(observed.producing_attestation.is_none());
            assert!(matches!(
                read_production_facts(
                    &reader,
                    &tables,
                    pending.namespace,
                    NamespaceSource::Confirmed,
                    &memory
                )
                .unwrap(),
                ControlFlow::Continue(None)
            ));
        }
        assert_eq!(memory.retained_bytes(), 0);
        control.confirmed = Some(location.edition);
        put_control(&store, &tables, pending.namespace, &control);
        for writing in [false, true] {
            let reader: Box<dyn StoreRead> = if writing {
                Box::new(store.write().unwrap())
            } else {
                Box::new(store.read().unwrap())
            };
            let failure = read_production_facts(
                &*reader,
                &tables,
                pending.namespace,
                NamespaceSource::Confirmed,
                &memory,
            )
            .unwrap_err();
            assert_unaccepted_confirmed(&failure, location);
            assert_eq!(memory.retained_bytes(), 0);
            let ControlFlow::Continue(Some(observed)) = read_production_facts(
                &*reader,
                &tables,
                pending.namespace,
                NamespaceSource::Observed,
                &memory,
            )
            .unwrap() else {
                panic!("expected observed facts without a stop")
            };
            assert!(!observed.current());
            assert!(!observed.measures.measures().read_revision_present);
            drop(observed);
            let outcome = super::super::NamespaceRead::builder()
                .namespace(&pending.namespace)
                .tables(&tables)
                .memory(&memory)
                .build()
                .assess(&*reader)
                .err()
                .expect("the census must require the accepted confirmed edition");
            assert_unaccepted_confirmed(&outcome, location);
            assert_eq!(memory.retained_bytes(), 0);
        }
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn resolved_roles_compare_their_own_actual_read_rows_and_never_invent_a_baseline() {
        let fixture = fixture(0, false);
        let locations = [fixture.confirmed, fixture.observed];
        let certificates = seed_role_reads(&fixture);
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        for writing in [false, true] {
            let reader: Box<dyn StoreRead> = if writing {
                Box::new(fixture.store.write().unwrap())
            } else {
                Box::new(fixture.store.read().unwrap())
            };
            for (position, role) in [NamespaceSource::Confirmed, NamespaceSource::Observed]
                .into_iter()
                .enumerate()
            {
                let ControlFlow::Continue(Some(resolved)) = read_production_facts(
                    &*reader,
                    &fixture.tables,
                    fixture.observed.namespace,
                    role,
                    &memory,
                )
                .unwrap() else {
                    panic!("expected production facts without a stop")
                };
                let live = memory.retained_bytes();
                assert_eq!(resolved.location, locations[position]);
                assert!(matches!(
                    resolved
                        .reads_equal(&*reader, &certificates[position], &mut || Ok(()))
                        .unwrap(),
                    ControlFlow::Continue(true)
                ));
                assert!(matches!(
                    resolved
                        .reads_equal(&*reader, &certificates[1 - position], &mut || Ok(()))
                        .unwrap(),
                    ControlFlow::Continue(false)
                ));
                assert_eq!(memory.retained_bytes(), live);
                drop(resolved);
                assert_eq!(memory.retained_bytes(), 32);
            }
        }
        let control = NamespaceControl {
            observed: fixture.observed.edition,
            confirmed: None,
            state: NamespaceState::Pending {
                cause: PendingCause::ReconstructionRequired,
            },
        };
        put_control(
            &fixture.store,
            &fixture.tables,
            fixture.observed.namespace,
            &control,
        );
        let reader = fixture.store.read().unwrap();
        assert!(matches!(
            read_production_facts(
                &reader,
                &fixture.tables,
                fixture.observed.namespace,
                NamespaceSource::Confirmed,
                &memory
            )
            .unwrap(),
            ControlFlow::Continue(None)
        ));
        assert!(
            reader
                .get(
                    fixture.tables.namespaces().unwrap(),
                    &fixture.confirmed.key()
                )
                .unwrap()
                .is_some()
        );
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    fn seed_role_reads(fixture: &Fixture) -> [precision_claims::ReadCertificate; 2] {
        use super::super::item_key::EditionItemKeyBytes;
        use crate::derived::storage::RowKind;
        use precision_claims::{ReadCertificate, ReadObservation, ReadSelector};
        let certificates = [
            b"confirmed actual reads".as_slice(),
            b"observed actual reads".as_slice(),
        ]
        .map(|witness| {
            ReadCertificate::new(vec![
                ReadObservation::builder()
                    .selector(ReadSelector::Policy)
                    .witness(InputIdentity::of_content(witness))
                    .build(),
            ])
        });
        let locations = [fixture.confirmed, fixture.observed];
        let mut writer = fixture.store.write().unwrap();
        for (location, certificate) in locations.iter().zip(&certificates) {
            let key =
                EditionItemKeyBytes::new(*location, RowKind::Read, &0_u64.to_be_bytes()).unwrap();
            assert_eq!(key.kind_prefix(), &key.as_slice()[..65]);
            writer
                .put(
                    fixture.tables.items().unwrap(),
                    key.as_slice(),
                    &encode_record(&certificate.observations()[0]).unwrap(),
                )
                .unwrap();
        }
        writer.commit().unwrap();
        certificates
    }

    fn assert_borrowed_roles(reader: &impl StoreRead, fixture: &Fixture) {
        let admission = crate::derived::tests::support::RecordingAdmission {
            bounds: ResourceBounds::builder().pass_memory_bytes(16_384).build(),
            peak: std::cell::Cell::new(0),
        };
        let memory = ScopedMemory::new(&admission);
        let allocations = allocation_counter::measure(|| {
            let ControlFlow::Continue(Some(observed)) = read_production_facts(
                reader,
                &fixture.tables,
                fixture.observed.namespace,
                NamespaceSource::Observed,
                &memory,
            )
            .unwrap() else {
                panic!("expected observed facts without a stop")
            };
            let first_retained = memory.retained_bytes();
            let inactive_digest = if fixture.observed_current {
                size_of::<EditionIdentity>()
            } else {
                0
            };
            assert_eq!(
                first_retained,
                (size_of_val(&observed) - inactive_digest) as u64
            );
            let ControlFlow::Continue(Some(confirmed)) = read_production_facts(
                reader,
                &fixture.tables,
                fixture.confirmed.namespace,
                NamespaceSource::Confirmed,
                &memory,
            )
            .unwrap() else {
                panic!("expected confirmed facts without a stop")
            };
            assert_eq!(memory.retained_bytes(), first_retained * 2);
            assert_eq!(observed.location, fixture.observed);
            assert_eq!(confirmed.location, fixture.confirmed);
            assert_eq!(observed.generation, FamilyGeneration::FIRST);
            assert_eq!(confirmed.generation, FamilyGeneration::FIRST);
            assert_eq!(observed.measures.content_digest(), fixture.observed_digest);
            assert_eq!(
                confirmed.measures.content_digest(),
                fixture.confirmed_digest
            );
            assert_eq!(observed.current(), fixture.observed_current);
            assert!(!confirmed.current());
            assert!(
                reader
                    .get(fixture.tables.catalog().unwrap(), b"guard released")
                    .unwrap()
                    .is_none()
            );
            drop(observed);
            assert_eq!(memory.retained_bytes(), first_retained);
            assert_eq!(
                confirmed.measures.content_digest(),
                fixture.confirmed_digest
            );
            drop(confirmed);
            assert_eq!(memory.retained_bytes(), 0);
        });
        println!(
            "resolved role workspace={}, allocation={allocations:?}",
            admission.peak.get()
        );
        assert!(allocations.bytes_max < 16_384, "{allocations:?}");
    }

    #[test]
    fn actual_readers_and_writers_resolve_borrowed_roles_with_all_results_retained() {
        let fixture = fixture(1_000, false);
        let reader = fixture.store.read().unwrap();
        assert_borrowed_roles(&reader, &fixture);
        drop(reader);
        let writer = fixture.store.write().unwrap();
        assert_borrowed_roles(&writer, &fixture);
    }

    #[test]
    fn confirmed_role_is_inert_even_when_both_roles_name_the_current_production() {
        let fixture = fixture(0, true);
        assert_eq!(fixture.observed, fixture.confirmed);
        let reader = fixture.store.read().unwrap();
        assert_borrowed_roles(&reader, &fixture);
        drop(reader);
        let writer = fixture.store.write().unwrap();
        assert_borrowed_roles(&writer, &fixture);
    }

    #[test]
    fn reverse_ownership_accepts_distinct_confirmed_and_observed_complete_sources() {
        let fixture = fixture(0, false);
        for writing in [false, true] {
            let reader: Box<dyn StoreRead> = if writing {
                Box::new(fixture.store.write().unwrap())
            } else {
                Box::new(fixture.store.read().unwrap())
            };
            let bounds = ResourceBounds::default();
            let memory = ScopedMemory::new(&bounds);
            let sibling = memory.reserve(32).unwrap();
            for (location, role) in [
                (fixture.observed, NamespaceSource::Observed),
                (fixture.confirmed, NamespaceSource::Confirmed),
            ] {
                let ControlFlow::Continue(resolved) =
                    super::super::ownership::read_owned_production(
                        &*reader,
                        &fixture.tables,
                        location,
                        &memory,
                    )
                    .unwrap()
                else {
                    panic!("unexpected stop")
                };
                assert_eq!(resolved.location, location);
                assert_eq!(resolved.source, role);
                assert!(!resolved.current());
                assert_eq!(memory.retained_bytes(), 32 + size_of_val(&resolved) as u64);
                drop(resolved);
                assert_eq!(memory.retained_bytes(), 32);
            }
            drop(sibling);
        }
    }

    #[test]
    fn source_census_counts_two_owned_physical_editions_and_one_logical_control() {
        use super::super::source_census::{SourcePartition, verify_source_census};
        let fixture = fixture(0, false);
        for writing in [false, true] {
            let reader: Box<dyn StoreRead> = if writing {
                Box::new(fixture.store.write().unwrap())
            } else {
                Box::new(fixture.store.read().unwrap())
            };
            let bounds = ResourceBounds::default();
            let memory = ScopedMemory::new(&bounds);
            let ControlFlow::Continue(namespaces) = verify_source_census(
                &*reader,
                &fixture.tables,
                SourcePartition::Namespaces,
                &memory,
                || Ok(()),
            )
            .unwrap() else {
                panic!("unexpected stop")
            };
            assert_eq!(
                (
                    namespaces.controls,
                    namespaces.productions,
                    namespaces.attestations
                ),
                (1, 2, 0)
            );
            let ControlFlow::Continue(attestations) = verify_source_census(
                &*reader,
                &fixture.tables,
                SourcePartition::Attestations,
                &memory,
                || Ok(()),
            )
            .unwrap() else {
                panic!("unexpected stop")
            };
            assert_eq!(
                (
                    attestations.controls,
                    attestations.productions,
                    attestations.attestations
                ),
                (0, 0, 2)
            );
            assert_eq!(
                memory.retained_bytes(),
                size_of_val(&namespaces) as u64 + size_of_val(&attestations) as u64
            );
            drop(namespaces);
            drop(attestations);
            assert_eq!(memory.retained_bytes(), 0);
        }
    }

    fn assert_attestation_refusal(reader: &impl StoreRead, fixture: &Fixture, noncanonical: bool) {
        use std::error::Error;
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let failure = read_production_facts(
            reader,
            &fixture.tables,
            fixture.observed.namespace,
            NamespaceSource::Observed,
            &memory,
        )
        .unwrap_err();
        if noncanonical {
            assert!(matches!(
                failure,
                JournalError::Derived(DerivedError::NonCanonical)
            ));
        } else {
            assert!(matches!(
                failure,
                JournalError::Derived(DerivedError::Attestation(_))
            ));
            let cause = failure
                .source()
                .unwrap()
                .source()
                .unwrap()
                .downcast_ref::<crate::derived::DerivedAttestationError>()
                .unwrap();
            assert!(
                matches!(cause, crate::derived::DerivedAttestationError::Missing { namespace }
                if *namespace == fixture.observed.namespace)
            );
        }
        assert_eq!(memory.retained_bytes(), 0);
        assert!(
            reader
                .get(fixture.tables.catalog().unwrap(), b"guard released")
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn missing_producing_attestation_refuses_the_actual_reader_and_writer_source() {
        let fixture = fixture(0, true);
        let mut writer = fixture.store.write().unwrap();
        writer
            .delete(
                fixture.tables.attestations().unwrap(),
                &fixture.observed.key(),
            )
            .unwrap();
        writer.commit().unwrap();
        let reader = fixture.store.read().unwrap();
        assert_attestation_refusal(&reader, &fixture, false);
        drop(reader);
        let writer = fixture.store.write().unwrap();
        assert_attestation_refusal(&writer, &fixture, false);
    }

    #[test]
    fn attestation_identity_precedes_the_original_recipe_overlap_on_both_store_modes() {
        use super::super::attestation::AttestationSourceError;
        use super::super::tests::item_fixture::item_fixture_with_attestation;
        use precision_resource_bounds::{ResourceBound, RunAttestation};
        use std::error::Error;

        let mut header = crate::derived::tests::support::stored_header();
        header.recipe.bounds = serde_json::from_value(serde_json::json!({
            ResourceBound::InputSize.name(): "17",
            ResourceBound::EntryCount.name(): "99",
        }))
        .unwrap();
        let attested: RunAttestation = serde_json::from_value(serde_json::json!({
            ResourceBound::InputSize.name(): "1",
            ResourceBound::EntryCount.name(): "2",
        }))
        .unwrap();
        let expected = InputIdentity::of_content(
            &precision_project_format::encode_identity(&attested).unwrap(),
        );
        let fixture = item_fixture_with_attestation(&header, &attested);
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let resolve = |reader: &dyn StoreRead| {
            read_production_facts(
                reader,
                &fixture.tables,
                fixture.source.namespace,
                NamespaceSource::Observed,
                &memory,
            )
            .unwrap_err()
        };
        let reader = fixture.store.read().unwrap();
        let failure = resolve(&reader);
        let cause = failure
            .source()
            .and_then(|source| source.source())
            .and_then(|source| source.downcast_ref::<crate::derived::DerivedAttestationError>());
        assert!(
            matches!(cause, Some(crate::derived::DerivedAttestationError::IdentityOverlap {
            namespace, bound: ResourceBound::InputSize,
        }) if *namespace == fixture.source.namespace)
        );
        drop(reader);
        assert_eq!(memory.retained_bytes(), 32);

        let replacement: RunAttestation = serde_json::from_value(serde_json::json!({
            ResourceBound::InputSize.name(): "3",
            ResourceBound::EntryCount.name(): "4",
        }))
        .unwrap();
        let replacement = precision_project_format::encode_identity(&replacement).unwrap();
        let actual = InputIdentity::of_content(&replacement);
        let mut writer = fixture.store.write().unwrap();
        writer
            .put(
                fixture.tables.attestations().unwrap(),
                &fixture.source.key(),
                &replacement,
            )
            .unwrap();
        let require_identity = |reader: &dyn StoreRead| {
            let failure = resolve(reader);
            let JournalError::Derived(DerivedError::StoredRow(source)) = failure else {
                panic!("expected original identity failure: {failure:?}");
            };
            assert!(
                matches!(source.downcast_ref::<AttestationSourceError>(), Some(AttestationSourceError::Identity {
                expected: found_expected, actual: found_actual,
            }) if (*found_expected, *found_actual) == (expected, actual))
            );
            assert_eq!(memory.retained_bytes(), 32);
        };
        require_identity(&writer);
        writer.commit().unwrap();
        require_identity(&fixture.store.read().unwrap());
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn namespace_key_validation_stops_before_unrelated_later_sources_and_keeps_same_namespace_ownership()
     {
        use super::super::identity::EditionIdentity;
        let fixture = fixture(0, true);
        let later = EditionLocation {
            namespace: NamespaceId::new(InputIdentity::from_digest([u8::MAX; 32])),
            edition: fixture.observed.edition,
        };
        assert!(later.namespace > fixture.observed.namespace);
        let mut writer = fixture.store.write().unwrap();
        for table in [
            fixture.tables.namespaces().unwrap(),
            fixture.tables.attestations().unwrap(),
        ] {
            writer
                .put(table, &later.key(), b"unrelated source bytes")
                .unwrap();
        }
        writer.commit().unwrap();
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        for writing in [false, true] {
            let reader: Box<dyn StoreRead> = if writing {
                Box::new(fixture.store.write().unwrap())
            } else {
                Box::new(fixture.store.read().unwrap())
            };
            let ControlFlow::Continue(Some(source)) = read_production_envelope(
                &*reader,
                &fixture.tables,
                &fixture.observed.namespace,
                NamespaceSource::Observed,
                &memory,
            )
            .unwrap() else {
                panic!("expected production source without a stop")
            };
            source
                .verify_namespace_keys(&*reader, &fixture.tables)
                .unwrap();
        }
        assert_eq!(memory.retained_bytes(), 0);
        let unowned = EditionLocation {
            namespace: fixture.observed.namespace,
            edition: EditionIdentity::new(InputIdentity::of_content(b"unowned same namespace")),
        };
        let mut writer = fixture.store.write().unwrap();
        writer
            .put(
                fixture.tables.namespaces().unwrap(),
                &unowned.key(),
                b"unowned bytes",
            )
            .unwrap();
        writer.commit().unwrap();
        for writing in [false, true] {
            let reader: Box<dyn StoreRead> = if writing {
                Box::new(fixture.store.write().unwrap())
            } else {
                Box::new(fixture.store.read().unwrap())
            };
            let ControlFlow::Continue(Some(source)) = read_production_envelope(
                &*reader,
                &fixture.tables,
                &fixture.observed.namespace,
                NamespaceSource::Observed,
                &memory,
            )
            .unwrap() else {
                panic!("expected production source without a stop")
            };
            let refused = source
                .verify_namespace_keys(&*reader, &fixture.tables)
                .unwrap_err();
            let JournalError::Derived(DerivedError::StoredRow(source)) = &refused else {
                panic!("original ownership refusal expected: {refused:?}");
            };
            assert!(
                matches!(source.downcast_ref::<super::super::ownership::ProductionOwnershipError>(),
                Some(super::super::ownership::ProductionOwnershipError::Unowned { location }) if *location == unowned)
            );
        }
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn noncanonical_producing_attestation_refuses_the_actual_reader_and_writer_source() {
        let fixture = fixture(0, true);
        let mut writer = fixture.store.write().unwrap();
        writer
            .put(
                fixture.tables.attestations().unwrap(),
                &fixture.observed.key(),
                b"{ }",
            )
            .unwrap();
        writer.commit().unwrap();
        let reader = fixture.store.read().unwrap();
        assert_attestation_refusal(&reader, &fixture, true);
        drop(reader);
        let writer = fixture.store.write().unwrap();
        assert_attestation_refusal(&writer, &fixture, true);
    }
}
