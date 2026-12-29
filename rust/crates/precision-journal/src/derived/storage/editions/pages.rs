//! Role-bound payload pages over validated immutable production sources.

use std::ops::{Bound, ControlFlow};

use precision_binary_model::InputIdentity;
use precision_claims::{Claim, ClaimId, NamespaceId};
use precision_project_format::{ModelSourceError, RecordError, SourceDocument, decode_record};
use precision_resource_bounds::{
    MemoryReservation, ResourceAdmission, ResourceBound, ScopedMemory,
};
use precision_store::StoreRead;
use precision_wire_model::{Projection, SourceConstruction, WireValue};

use super::super::emission::hash_value_checked;
use super::binding_integer::BindingInteger;
use super::claim_source::match_candidate_after_checkpoint;
use super::item_key::{EditionItemKey, EditionItemKeyBytes};
use super::item_partition::verify_item_partition;
use super::location::EditionLocation;
use super::payload_binding::PayloadBinding;
use super::payload_page_request::PayloadPageRequest;
use super::resolve::read_production_facts;
use crate::derived::FamilyTables;
use crate::derived::storage::RowKind;
use crate::derived::storage::catalog_root::ReservedCatalogRoot;
use crate::derived::storage::generation::tables_of;
use crate::derived::storage::keys::NAMESPACE_KEY_LEN;
use crate::derived::storage::namespace_measures::NamespaceMeasures;
use crate::derived::storage::stored_row::{checked_replay_source_failure, row_failure};
use crate::schema::FamilyGeneration;
use crate::{DerivedError, JournalError, NamespaceEvidence, NamespaceEvidenceRef, NamespaceSource};

mod partition_witness;

pub(crate) use partition_witness::PartitionWitness;

type PageRead<'a, R> = (&'a R, &'a PartitionWitness);

#[derive(Clone, Copy, PartialEq, Eq)]
struct PagePosition {
    location: EditionLocation,
    generation: FamilyGeneration,
}

struct PageSource<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    position: PagePosition,
    binding: InputIdentity,
    _reservation: MemoryReservation<'memory, 'resources, A>,
}

/// Claims from an explicit role, or no page when that confirmed baseline is unavailable.
///
/// A token cannot cross roles, physical families, payloads or catalogue incarnations.
pub(crate) fn claim_page_from<A>(
    read: PageRead<'_, impl StoreRead>,
    request: &PayloadPageRequest<ClaimId>,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), Option<crate::ListingPage<InputIdentity, Claim>>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let reader = read.0;
    let ControlFlow::Continue(source) = read_page_source(read, request, memory, checkpoint)? else {
        return Ok(ControlFlow::Break(()));
    };
    let Some(source) = source else {
        return Ok(ControlFlow::Continue(None));
    };
    let namespace = request.namespace;
    let start = claim_start(source.position, request)?;
    // TODO: Retain owned result admissions through the complete response consumption.
    let mut items = Vec::new();
    if visit_page(
        reader,
        &source.position,
        &start,
        request,
        memory,
        checkpoint,
        |key, bytes| {
            memory
                .admission()
                .check(ResourceBound::EntryCount, items.len() as u64 + 1)
                .map_err(Into::<DerivedError>::into)?;
            let claim: Claim = decode_record(bytes).map_err(DerivedError::from)?;
            if key.kind() != RowKind::Claim || claim.id().digest().as_slice() != key.suffix() {
                return Err(DerivedError::RowKeyMismatch { namespace }.into());
            }
            items.push(claim);
            Ok(ControlFlow::Continue(()))
        },
    )?
    .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(Some(crate::ListingPage {
        binding: source.binding,
        items,
    })))
}

fn claim_start(
    source: PagePosition,
    request: &PayloadPageRequest<ClaimId>,
) -> Result<EditionItemKeyBytes, DerivedError> {
    EditionItemKeyBytes::new(
        source.location,
        RowKind::Claim,
        request
            .after
            .as_ref()
            .map_or(&[0; NAMESPACE_KEY_LEN], |claim| claim.digest()),
    )
    .map_err(row_failure)
}

/// Lends one admitted Claim at a time from the verified page's original reader.
pub(crate) fn visit_claim_page<A, V>(
    read: PageRead<'_, impl StoreRead>,
    request: &PayloadPageRequest<ClaimId>,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    mut consume: impl FnMut(&Claim) -> Result<(), V>,
) -> Result<ControlFlow<(), Result<Option<InputIdentity>, V>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    V: std::error::Error + 'static,
{
    visit_constructed_page(
        read,
        request,
        memory,
        checkpoint,
        |position| claim_start(position, request),
        |_| Ok(()),
        |key, (), claim: &Claim| {
            if key.kind() != RowKind::Claim || claim.id().digest().as_slice() != key.suffix() {
                return Err(DerivedError::RowKeyMismatch {
                    namespace: request.namespace,
                }
                .into());
            }
            Ok(consume(claim))
        },
    )
}

/// Lends each original ordinal under its stored-model capacity.
pub(crate) fn visit_ordinal_page<T, A, V>(
    read: PageRead<'_, impl StoreRead>,
    request: &PayloadPageRequest<usize>,
    kind: RowKind,
    wrap: impl for<'row> Fn(&'row T) -> NamespaceEvidenceRef<'row>,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    mut consume: impl FnMut(usize, NamespaceEvidenceRef<'_>) -> Result<(), V>,
) -> Result<ControlFlow<(), Result<Option<InputIdentity>, V>>, JournalError>
where
    T: SourceConstruction<Value = T> + WireValue,
    T::Error: Send + Sync,
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    V: std::error::Error + 'static,
{
    visit_constructed_page(
        read,
        request,
        memory,
        checkpoint,
        |position| ordinal_start(position, request, kind),
        |key| require_ordinal_key(key, request.namespace, kind).map_err(JournalError::from),
        |_, index, value: &T| Ok(consume(index, wrap(value))),
    )
}

fn visit_constructed_page<A, C, T, K, V>(
    read: PageRead<'_, impl StoreRead>,
    request: &PayloadPageRequest<C>,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    first_key: impl FnOnce(PagePosition) -> Result<EditionItemKeyBytes, DerivedError>,
    prepare_key: impl Fn(&EditionItemKey<'_>) -> Result<K, JournalError>,
    mut consume: impl FnMut(&EditionItemKey<'_>, K, &T) -> Result<Result<(), V>, JournalError>,
) -> Result<ControlFlow<(), Result<Option<InputIdentity>, V>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    T: SourceConstruction<Value = T> + WireValue,
    T::Error: Send + Sync,
    K: Copy,
    V: std::error::Error + 'static,
{
    let reader = read.0;
    let ControlFlow::Continue(source) =
        read_page_source(read, request, memory, &mut || checkpoint())?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let Some(source) = source else {
        return Ok(ControlFlow::Continue(Ok(None)));
    };
    let start = first_key(source.position)?;
    let frame_bytes = precision_wire_model::checked_workspace_size(
        0,
        &[
            size_of_val(&consume),
            size_of_val(&prepare_key),
            size_of::<Option<V>>(),
            size_of::<K>(),
            size_of::<Result<K, JournalError>>(),
            size_of::<
                Result<
                    Projection,
                    ModelSourceError<A::Error, T::Error, RowVisitError<V>, JournalError>,
                >,
            >(),
            size_of::<Result<Result<(), V>, JournalError>>(),
            size_of::<u64>(),
        ],
    )
    .map_err(DerivedError::from)?;
    let _frame = memory
        .reserve(frame_bytes)
        .map_err(Into::<DerivedError>::into)?;
    let mut selected = None;
    let mut count = 0;
    let stable = reader.has_stable_read_view();
    let visit = visit_page(
        reader,
        &source.position,
        &start,
        request,
        memory,
        &mut || checkpoint(),
        |key, bytes| {
            let next = memory
                .admission()
                .checked_total(ResourceBound::EntryCount, count, 1)
                .map_err(Into::<DerivedError>::into)?;
            let prepared = prepare_key(key)?;
            let ControlFlow::Continue(document) =
                SourceDocument::parse_checked(bytes, memory, checkpoint)
                    .map_err(checked_replay_source_failure::<A>)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            let projected = document.with_constructed_model::<T, _>(&mut |value| {
                if !stable {
                    match match_candidate_after_checkpoint(bytes, value, memory, checkpoint)
                        .map_err(RowVisitError::Source)?
                    {
                        ControlFlow::Continue(true) => {}
                        ControlFlow::Continue(false) => {
                            return Err(RowVisitError::Source(
                                DerivedError::from(RecordError::NotCanonical).into(),
                            ));
                        }
                        ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
                    }
                }
                consume(key, prepared, value)
                    .map_err(RowVisitError::Source)?
                    .map_err(RowVisitError::Consumer)?;
                Ok(ControlFlow::Continue(()))
            });
            match projected {
                Ok(Projection::Completed) => {
                    count = next;
                    Ok(ControlFlow::Continue(()))
                }
                Ok(Projection::Stopped) => Ok(ControlFlow::Break(())),
                Err(ModelSourceError::Source { source }) => {
                    Err(checked_replay_source_failure::<A>(source))
                }
                Err(ModelSourceError::Domain { source }) => Err(row_failure(source).into()),
                Err(ModelSourceError::Visitor {
                    source: RowVisitError::Source(source),
                }) => Err(source),
                Err(ModelSourceError::Visitor {
                    source: RowVisitError::Consumer(source),
                }) => {
                    selected = Some(source);
                    Ok(ControlFlow::Break(()))
                }
            }
        },
    )?;
    if let Some(source) = selected {
        return Ok(ControlFlow::Continue(Err(source)));
    }
    Ok(visit.map_continue(|()| Ok(Some(source.binding))))
}

#[derive(Debug, thiserror::Error)]
enum RowVisitError<V: std::error::Error + 'static> {
    #[error("the admitted row's stored record was refused")]
    Source(#[source] JournalError),
    #[error("the admitted row was refused by its consumer")]
    Consumer(#[source] V),
}

/// Evidence rows with their ordinals, listed under the binding of their source.
type EvidencePage = crate::ListingPage<InputIdentity, (usize, NamespaceEvidence)>;

/// Ordinal payload rows from the exact selected role and complete validated source.
pub(crate) fn ordinal_page_from<T, A>(
    read: PageRead<'_, impl StoreRead>,
    request: &PayloadPageRequest<usize>,
    kind: RowKind,
    wrap: fn(T) -> NamespaceEvidence,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), Option<EvidencePage>>, JournalError>
where
    T: serde::Serialize + serde::de::DeserializeOwned,
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let reader = read.0;
    let ControlFlow::Continue(source) = read_page_source(read, request, memory, checkpoint)? else {
        return Ok(ControlFlow::Break(()));
    };
    let Some(source) = source else {
        return Ok(ControlFlow::Continue(None));
    };
    let start = ordinal_start(source.position, request, kind)?;
    // TODO: Retain owned result admissions through the complete response consumption.
    let mut items = Vec::new();
    if visit_page(
        reader,
        &source.position,
        &start,
        request,
        memory,
        checkpoint,
        |key, bytes| {
            memory
                .admission()
                .check(ResourceBound::EntryCount, items.len() as u64 + 1)
                .map_err(Into::<DerivedError>::into)?;
            let position = require_ordinal_key(key, request.namespace, kind)?;
            let value = decode_record(bytes).map_err(DerivedError::from)?;
            items.push((position, wrap(value)));
            Ok(ControlFlow::Continue(()))
        },
    )?
    .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(Some(crate::ListingPage {
        binding: source.binding,
        items,
    })))
}

fn ordinal_start(
    source: PagePosition,
    request: &PayloadPageRequest<usize>,
    kind: RowKind,
) -> Result<EditionItemKeyBytes, DerivedError> {
    let ordinal = request
        .after
        .map(u64::try_from)
        .transpose()
        .map_err(|_| DerivedError::RowKeyMismatch {
            namespace: request.namespace,
        })?
        .unwrap_or(0)
        .to_be_bytes();
    EditionItemKeyBytes::new(source.location, kind, &ordinal).map_err(row_failure)
}

fn require_ordinal_key(
    key: &EditionItemKey<'_>,
    namespace: NamespaceId,
    kind: RowKind,
) -> Result<usize, DerivedError> {
    let digits = key
        .suffix()
        .try_into()
        .map_err(|_| DerivedError::RowKeyMismatch { namespace })?;
    let ordinal = u64::from_be_bytes(digits);
    key.require_ordinal(ordinal).map_err(row_failure)?;
    if key.kind() != kind {
        return Err(DerivedError::RowKeyMismatch { namespace });
    }
    usize::try_from(ordinal).map_err(|_| DerivedError::RowKeyMismatch { namespace })
}

fn read_page_source<'memory, 'resources, C, A>(
    read: PageRead<'_, impl StoreRead>,
    request: &PayloadPageRequest<C>,
    memory: &'memory ScopedMemory<'resources, A>,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), Option<PageSource<'memory, 'resources, A>>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if crate::derived::checked_checkpoint(checkpoint)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let (reader, witness) = read;
    let ControlFlow::Continue(root) = ReservedCatalogRoot::read_stored(reader, memory)? else {
        return Ok(ControlFlow::Break(()));
    };
    if crate::derived::checked_checkpoint(checkpoint)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let incarnation_memory = memory
        .reserve(size_of::<InputIdentity>() as u64)
        .map_err(Into::<DerivedError>::into)?;
    let incarnation = root.root().incarnation;
    drop(root);
    let position_bytes =
        (size_of::<PagePosition>() + size_of::<MemoryReservation<'_, '_, A>>()) as u64;
    let (position, measures, mut reservation) = {
        let tables = tables_of(reader, request.namespace)?;
        let ControlFlow::Continue(resolved) =
            read_production_facts(reader, &tables, request.namespace, request.source, memory)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if crate::derived::checked_checkpoint(checkpoint)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let Some(resolved) = resolved else {
            return unavailable(request.binding).map(ControlFlow::Continue);
        };
        // The same store view owns the proven role and attestation. Carry only
        // the location and measures required to validate the item partition.
        let reservation = memory
            .reserve(position_bytes)
            .map_err(Into::<DerivedError>::into)?;
        let position = PagePosition {
            location: resolved.location,
            generation: resolved.generation,
        };
        (position, resolved.measures, reservation)
    };
    let verified = witness.covers(reader, position, request);
    let validation = if verified {
        crate::derived::checked_checkpoint(checkpoint)?
    } else {
        require_items(reader, position, measures.measures(), memory, checkpoint)?
    };
    if validation.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let page = reservation.grow(size_of::<PageSource<'_, '_, A>>() as u64 - position_bytes);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    page.map_err(Into::<DerivedError>::into)?;
    let digest = measures.content_digest();
    drop(measures);
    let ControlFlow::Continue(binding) = payload_binding(
        position,
        digest,
        request.source,
        incarnation,
        memory,
        checkpoint,
    )?
    else {
        return Ok(ControlFlow::Break(()));
    };
    drop(incarnation_memory);
    require_binding(request.binding, binding)?;
    if !verified {
        witness.record(reader, position, request.source, binding);
    }
    Ok(ControlFlow::Continue(Some(PageSource {
        position,
        binding,
        _reservation: reservation,
    })))
}

fn visit_page<C, A>(
    reader: &impl StoreRead,
    position: &PagePosition,
    key: &EditionItemKeyBytes,
    request: &PayloadPageRequest<C>,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    mut consume: impl FnMut(&EditionItemKey<'_>, &[u8]) -> Result<ControlFlow<()>, JournalError>,
) -> Result<ControlFlow<()>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if crate::derived::checked_checkpoint(checkpoint)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let limit = request.limit;
    let _frame = memory
        .reserve(
            (size_of_val(&consume)
                + size_of::<&mut ()>()
                + size_of::<EditionItemKey<'_>>()
                + size_of::<Option<JournalError>>()
                + size_of::<bool>()
                + size_of::<usize>()) as u64,
        )
        .map_err(Into::<DerivedError>::into)?;
    if limit == 0 {
        return Ok(ControlFlow::Continue(()));
    }
    let prefix = key.kind_prefix();
    let start = if request.after.is_some() {
        Bound::Excluded(key.as_slice())
    } else {
        Bound::Included(prefix)
    };
    let mut seen = 0;
    let mut failure = None;
    let mut stopped = false;
    let visited = reader.visit_range(
        FamilyTables::of(position.generation).items()?,
        start,
        Bound::Unbounded,
        &mut |key, bytes| {
            if !key.starts_with(prefix) || seen == limit {
                return ControlFlow::Break(());
            }
            let consumed = crate::derived::checked_checkpoint(checkpoint).and_then(|flow| {
                if flow.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                let consumed = EditionItemKey::read(key, position.location)
                    .map_err(row_failure)
                    .map_err(JournalError::from)
                    .and_then(|key| consume(&key, bytes))?;
                match consumed {
                    ControlFlow::Continue(()) => crate::derived::checked_checkpoint(checkpoint),
                    ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
                }
            });
            match consumed {
                Ok(ControlFlow::Continue(())) => {
                    seen += 1;
                    if seen == limit {
                        ControlFlow::Break(())
                    } else {
                        ControlFlow::Continue(())
                    }
                }
                Ok(ControlFlow::Break(())) => {
                    stopped = true;
                    ControlFlow::Break(())
                }
                Err(cause) => {
                    failure = Some(cause);
                    ControlFlow::Break(())
                }
            }
        },
    );
    if let Some(cause) = failure {
        return Err(cause);
    }
    if stopped {
        return Ok(ControlFlow::Break(()));
    }
    visited?;
    crate::derived::checked_checkpoint(checkpoint)
}

fn unavailable<T>(binding: Option<InputIdentity>) -> Result<Option<T>, JournalError> {
    if binding.is_some() {
        Err(DerivedError::StaleCursor.into())
    } else {
        Ok(None)
    }
}

fn require_items<A>(
    reader: &impl StoreRead,
    position: PagePosition,
    measures: &NamespaceMeasures,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<()>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    // TODO: Inherit the enclosing operation's cumulative work accounting.
    let ControlFlow::Continue(mut verified) = verify_item_partition(
        reader,
        &FamilyTables::of(position.generation),
        position.location,
        Some(measures),
        &[],
        memory,
        checkpoint,
    )?
    else {
        return Ok(ControlFlow::Break(()));
    };
    if let Some(outcome) = verified.unverified.take() {
        return Err(DerivedError::NamespaceUnverified { outcome }.into());
    }
    drop(verified);
    crate::derived::checked_checkpoint(checkpoint)
}

fn require_binding(
    binding: Option<InputIdentity>,
    actual: InputIdentity,
) -> Result<(), JournalError> {
    if binding.is_some_and(|expected| expected != actual) {
        return Err(DerivedError::StaleCursor.into());
    }
    Ok(())
}

fn payload_binding<A>(
    position: PagePosition,
    digest: InputIdentity,
    source: NamespaceSource,
    incarnation: InputIdentity,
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
    let _reservation = memory
        .reserve(size_of::<PayloadBinding>() as u64)
        .map_err(Into::<DerivedError>::into)?;
    let binding = PayloadBinding::builder()
        .namespace(position.location.namespace)
        .source(source)
        .content(digest)
        .generation(BindingInteger::new(position.generation.get()))
        .incarnation(incarnation)
        .build();
    hash_value_checked(&binding, memory, checkpoint)
}

#[cfg(test)]
mod tests;
