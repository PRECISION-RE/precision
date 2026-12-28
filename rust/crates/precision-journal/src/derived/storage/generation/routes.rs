//! Namespace routes: the generation a namespace's family rows are read and written through.
//!
//! A new namespace takes the generation the layout selector names, read in the transaction that creates it; an
//! existing namespace whose route is missing is a typed refusal, never a fallback generation.

use std::{
    num::NonZeroU64,
    ops::{Bound, ControlFlow},
};

use precision_claims::NamespaceId;
use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};
use precision_store::{StoreError, StoreRead, StoreWriter, VisitOutcome};

use super::fences::{FenceRecord, Fences};
use super::{
    ActiveFamilies, FamilyDirectory, RowRoute, ScopedFences, is_fenced, selected_generation,
};
use crate::JournalError;
use crate::constants::STATE_TABLE;
use crate::derived::isolation_buffer::grow_projection_checked;
use crate::derived::storage::cursor::namespace_of_key;
use crate::derived::storage::editions::namespace_of_source_key;
use crate::derived::storage::keys;
use crate::derived::storage::prepared_range::{
    PreparedRow, visit_prepared_range, visit_raw_prefix,
};
use crate::derived::{
    DerivedError, FamilyTables, ScopedFamilyTable, checked_checkpoint, projection_entry,
};
use crate::schema::{
    FamilyGeneration, FamilyRole, FamilyState, LayoutDirectoryError, NamespaceFence,
    NamespaceRoute, RouteReview,
};

pub(super) const ROUTE_KEY_BYTES: usize = NamespaceRoute::PREFIX.len() + keys::NAMESPACE_KEY_LEN;

const ROUTE_PREFIX: &[u8; NamespaceRoute::PREFIX.len()] =
    NamespaceRoute::PREFIX.first_chunk().unwrap();
const ROUTE_PREFIX_END: [u8; ROUTE_PREFIX.len()] = {
    let mut end = *ROUTE_PREFIX;
    let [.., last] = &mut end;
    *last += 1;
    end
};
pub(super) const RESUME_TAG_BYTES: u64 =
    (size_of::<Option<[u8; ROUTE_KEY_BYTES]>>() - ROUTE_KEY_BYTES) as u64;
type RoutedNamespace = (NamespaceId, FamilyGeneration);

enum PreparedRoute {
    Missing,
    InvalidKey,
    InvalidValue(LayoutDirectoryError),
    Selected {
        namespace: NamespaceId,
        generation: [u8; size_of::<u64>()],
    },
}

impl PreparedRoute {
    fn read(key: &[u8], value: &[u8]) -> Self {
        let Some(namespace) =
            NamespaceRoute::namespace_key_of(key).and_then(|key| namespace_of_key(key).ok())
        else {
            return Self::InvalidKey;
        };
        match NamespaceRoute::decode(value) {
            Ok(route) => Self::Selected {
                namespace,
                generation: route.generation().get().to_ne_bytes(),
            },
            Err(error) => Self::InvalidValue(error),
        }
    }

    #[expect(
        clippy::expect_used,
        reason = "the bytes come from a decoded, positive generation"
    )]
    fn finish(self) -> Result<Option<RoutedNamespace>, JournalError> {
        match self {
            Self::Missing => Ok(None),
            Self::InvalidKey => Err(DerivedError::NonCanonical.into()),
            Self::InvalidValue(source) => Err(JournalError::NamespaceRouteRefused { source }),
            Self::Selected {
                namespace,
                generation,
            } => {
                let generation = NonZeroU64::new(u64::from_ne_bytes(generation))
                    .expect("a decoded route generation is positive");
                Ok(Some((namespace, FamilyGeneration::new(generation))))
            }
        }
    }
}

/// Delivers every route in digest order after releasing the native range guard.
pub(super) fn visit_routes<Stopped>(
    reader: &(impl StoreRead + ?Sized),
    memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    visit: impl FnMut(NamespaceId, FamilyGeneration) -> Result<ControlFlow<Stopped>, JournalError>,
) -> Result<ControlFlow<(), ControlFlow<Stopped>>, JournalError> {
    let mut visit = visit;
    visit_routes_after(
        reader,
        None,
        memory,
        checkpoint,
        |namespace, generation, _| visit(namespace, generation),
    )
}

/// Delivers routes strictly after the cursor without retaining the preceding row or a page of route values.
pub(in crate::derived::storage) fn visit_routes_after<'memory, 'resources, Stopped, A>(
    reader: &(impl StoreRead + ?Sized),
    after: Option<NamespaceId>,
    memory: &'memory ScopedMemory<'resources, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    mut visit: impl FnMut(
        NamespaceId,
        FamilyGeneration,
        &mut MemoryReservation<'memory, 'resources, A>,
    ) -> Result<ControlFlow<Stopped>, JournalError>,
) -> Result<ControlFlow<(), ControlFlow<Stopped>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if checked_checkpoint(&mut || checkpoint())?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let resume_bytes = if after.is_some() {
        ROUTE_KEY_BYTES as u64
    } else {
        0
    };
    let cursor = memory.reserve(RESUME_TAG_BYTES + resume_bytes);
    if projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let mut cursor = cursor.map_err(Into::<DerivedError>::into)?;
    let mut resume = after.map(route_key);
    loop {
        let start = resume
            .as_ref()
            .map_or(Bound::Included(&ROUTE_PREFIX[..]), |key| {
                Bound::Excluded(&key[..])
            });
        // The byte-aligned route selection and the backend reply are separate
        // values through the visit. The backend's verdict is consumed first.
        let attempt_bytes =
            size_of::<PreparedRoute>() + size_of::<Result<VisitOutcome, StoreError>>();
        let admission = memory.reserve(attempt_bytes as u64);
        if projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let mut admission = admission.map_err(Into::<DerivedError>::into)?;
        let mut prepared = PreparedRoute::Missing;
        let visited = reader.visit_range(
            STATE_TABLE,
            start,
            Bound::Excluded(&ROUTE_PREFIX_END),
            &mut |key, value| {
                prepared = PreparedRoute::read(key, value);
                ControlFlow::Break(())
            },
        );
        if projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        visited?;
        let Some((namespace, generation)) = prepared.finish()? else {
            return Ok(ControlFlow::Continue(ControlFlow::Continue(())));
        };
        // Keep only the callback arguments after the backend result has been consumed.
        let retired = admission.shrink((attempt_bytes - size_of::<RoutedNamespace>()) as u64);
        debug_assert!(retired);
        if resume.take().is_some() {
            let retired = cursor.shrink(ROUTE_KEY_BYTES as u64);
            debug_assert!(retired);
        }
        if projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if let ControlFlow::Break(stopped) = visit(namespace, generation, &mut admission)? {
            return Ok(ControlFlow::Continue(ControlFlow::Break(stopped)));
        }
        if checked_checkpoint(&mut || checkpoint())?.is_break()
            || grow_projection_checked(&mut cursor, ROUTE_KEY_BYTES as u64)?.is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        resume = Some(route_key(namespace));
    }
}

/// Resolves and checks the one active family header named by a decoded route.
pub(super) fn require_route_header<'families>(
    reader: &(impl StoreRead + ?Sized),
    families: &'families ActiveFamilies,
    namespace: NamespaceId,
    generation: FamilyGeneration,
) -> Result<&'families FamilyTables, JournalError> {
    let Some(tables) = families.tables_of(generation) else {
        return Err(DerivedError::RouteToInactiveFamily {
            namespace,
            generation: generation.get(),
        }
        .into());
    };
    let mut present = false;
    reader.visit(
        tables.namespaces()?,
        namespace.identity().digest(),
        &mut |_, _| {
            present = true;
            ControlFlow::Break(())
        },
    )?;
    if !present {
        return Err(DerivedError::RouteWithoutHeader { namespace }.into());
    }
    Ok(tables)
}

/// The state key of the route of `namespace`.
pub(super) fn route_key(
    namespace: NamespaceId,
) -> [u8; NamespaceRoute::PREFIX.len() + keys::NAMESPACE_KEY_LEN] {
    route_key_for_digest(namespace.identity_ref().digest())
}

fn route_key_for_digest(
    digest: &[u8; keys::NAMESPACE_KEY_LEN],
) -> [u8; NamespaceRoute::PREFIX.len() + keys::NAMESPACE_KEY_LEN] {
    let mut key = [0; NamespaceRoute::PREFIX.len() + keys::NAMESPACE_KEY_LEN];
    let (prefix, stored_digest) = key.split_at_mut(NamespaceRoute::PREFIX.len());
    prefix.copy_from_slice(NamespaceRoute::PREFIX);
    stored_digest.copy_from_slice(digest);
    key
}

/// The bytes a route adds to the accounting: its key, then its encoded value.
pub(crate) fn route_bytes(key: &[u8]) -> u64 {
    u64::try_from(key.len())
        .unwrap_or(u64::MAX)
        .saturating_add(NamespaceRoute::ENCODED_BYTES)
}

/// The generation `namespace` is routed through.
///
/// # Errors
///
/// [`JournalError::NamespaceRouteMissing`] when the route is absent, and
/// [`JournalError::NamespaceRouteRefused`] when it does not decode.
pub(crate) fn namespace_generation(
    reader: &(impl StoreRead + ?Sized),
    namespace: NamespaceId,
) -> Result<FamilyGeneration, JournalError> {
    namespace_generation_for_digest(reader, namespace.identity_ref().digest())
}

pub(super) fn namespace_generation_for_digest(
    reader: &(impl StoreRead + ?Sized),
    digest: &[u8; keys::NAMESPACE_KEY_LEN],
) -> Result<FamilyGeneration, JournalError> {
    let mut route = None;
    reader.visit(
        STATE_TABLE,
        &route_key_for_digest(digest),
        &mut |_, bytes| {
            route = Some(NamespaceRoute::decode(bytes));
            ControlFlow::Break(())
        },
    )?;
    route
        .ok_or(JournalError::NamespaceRouteMissing)?
        .map(NamespaceRoute::generation)
        .map_err(|source| JournalError::NamespaceRouteRefused { source })
}

/// The tables of the active family `namespace` is routed through.
///
/// # Errors
///
/// The refusals of [`namespace_generation`], and [`DerivedError::RouteToInactiveFamily`] when the route names a
/// family that is sealed or not listed.
pub(crate) fn tables_of(
    reader: &(impl StoreRead + ?Sized),
    namespace: NamespaceId,
) -> Result<FamilyTables, JournalError> {
    let generation = namespace_generation(reader, namespace)?;
    if FamilyDirectory::read(reader)?.state_of(generation) != Some(FamilyState::Active) {
        return Err(DerivedError::RouteToInactiveFamily {
            namespace,
            generation: generation.get(),
        }
        .into());
    }
    Ok(FamilyTables::of(generation))
}

/// The standing of a row of `namespace` found in the family of `tables`: routed there, or fenced there.
///
/// A row of a namespace fenced in this family is the family's raw evidence whatever the namespace's route says now,
/// since the namespace may have been published again in a later family.
///
/// # Errors
///
/// [`DerivedError::RowOutsideRoute`] for a row that is neither routed to its family nor fenced in it,
/// [`JournalError::NamespaceRouteMissing`] when there is no route and no fence, and the refusals of
/// [`namespace_generation`] and the store error of the fence read.
pub(crate) fn require_routed_to(
    reader: &(impl StoreRead + ?Sized),
    namespace: NamespaceId,
    tables: &FamilyTables,
) -> Result<RowRoute, JournalError> {
    let routed = match namespace_generation(reader, namespace) {
        Ok(routed) if routed == tables.generation() => return Ok(RowRoute::Routed),
        Ok(routed) => Some(routed),
        Err(JournalError::NamespaceRouteMissing) => None,
        Err(other) => return Err(other),
    };
    if is_fenced(reader, namespace, tables.generation())? {
        return Ok(RowRoute::Fenced);
    }
    match routed {
        Some(routed) => Err(DerivedError::RowOutsideRoute {
            namespace,
            found: tables.generation().get(),
            routed: routed.get(),
        }
        .into()),
        None => Err(JournalError::NamespaceRouteMissing),
    }
}

/// Writes the route of a namespace created in the selector generation, and returns the bytes it adds.
///
/// A route that already exists is replaced in place and adds no bytes.
pub(crate) fn create_route(
    writer: &mut impl StoreWriter,
    namespace: NamespaceId,
) -> Result<u64, JournalError> {
    let key = route_key(namespace);
    let generation = selected_generation(writer)?;
    let existed = writer.get(STATE_TABLE, &key)?.is_some();
    writer.put(STATE_TABLE, &key, &NamespaceRoute::of(generation).encode())?;
    Ok(if existed { 0 } else { route_bytes(&key) })
}

/// Removes the route of a namespace, and returns the bytes it removes.
pub(crate) fn remove_route(
    writer: &mut impl StoreWriter,
    namespace: NamespaceId,
) -> Result<u64, JournalError> {
    let key = route_key(namespace);
    if writer.get(STATE_TABLE, &key)?.is_none() {
        return Ok(0);
    }
    writer.delete(STATE_TABLE, &key)?;
    Ok(route_bytes(&key))
}

/// Reviews the namespace routes against the family tables of the `active` generations, read without creating any
/// table.
///
/// Every namespace header of an active family must have a route that decodes and names the generation whose table
/// holds the header, and every route must name an active family whose header table holds the namespace's header.
/// The review counts the headers without a route and the routes without a header, and keeps the first refusal;
/// admission turns them into typed refusals of the store, with its bytes unchanged.
///
/// # Errors
///
/// The store error of a scan or of a read.
pub(crate) fn review_routes(
    reader: &(impl StoreRead + ?Sized),
    active: impl Iterator<Item = FamilyGeneration> + Clone,
    memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), RouteReview>, JournalError> {
    if checked_checkpoint(&mut || checkpoint())?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    // Validate every fence before reviewing routes. A stable view can answer exact
    // membership later from the same bytes without holding an owned index.
    if reader.has_stable_read_view() {
        {
            let decoded = memory.reserve((size_of::<FenceRecord>() + size_of::<u64>()) as u64);
            if projection_entry()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            let _decoded = decoded.map_err(Into::<DerivedError>::into)?;
            // The range guard is active during validation. Check only projection there.
            if Fences::count_bytes_until(reader, &mut projection_entry)?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
        }
        return review_route_rows(
            reader,
            active,
            memory,
            checkpoint,
            |namespace, generation| {
                let lookup = memory.reserve((NamespaceFence::KEY_BYTES + size_of::<bool>()) as u64);
                if projection_entry()?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                let _lookup = lookup.map_err(Into::<DerivedError>::into)?;
                is_fenced(reader, namespace, generation).map(ControlFlow::Continue)
            },
        );
    }
    ScopedFences::with_read_in(reader, memory, &|| Ok(()), |fences| {
        review_route_rows(
            reader,
            active,
            memory,
            checkpoint,
            |namespace, generation| {
                Ok(ControlFlow::Continue(
                    fences.contains(generation, namespace),
                ))
            },
        )
    })
}

fn review_route_rows(
    reader: &(impl StoreRead + ?Sized),
    active: impl Iterator<Item = FamilyGeneration> + Clone,
    memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    fenced: impl FnMut(NamespaceId, FamilyGeneration) -> Result<ControlFlow<(), bool>, JournalError>,
) -> Result<ControlFlow<(), RouteReview>, JournalError> {
    const PREFIX: &[u8; NamespaceRoute::PREFIX.len()] =
        NamespaceRoute::PREFIX.first_chunk().unwrap();
    let mut review = RouteReview::default();
    let mut inactive = 0u64;
    let ControlFlow::Continue(ControlFlow::Continue(())) =
        visit_raw_prefix::<{ NamespaceRoute::PREFIX.len() }, ROUTE_KEY_BYTES, _, _, _>(
            reader,
            STATE_TABLE,
            PREFIX,
            memory,
            checkpoint,
            |key, value| {
                if NamespaceRoute::namespace_key_of(key).is_none() {
                    return Ok(PreparedRow::SkipRow);
                }
                match NamespaceRoute::decode(value) {
                    Ok(decoded)
                        if active
                            .clone()
                            .any(|generation| generation == decoded.generation()) =>
                    {
                        Ok(PreparedRow::Deliver(decoded.generation()))
                    }
                    Ok(_) => {
                        inactive = inactive.saturating_add(1);
                        Ok(PreparedRow::SkipRow)
                    }
                    Err(source) => {
                        review.refused.get_or_insert(source);
                        Ok(PreparedRow::SkipRow)
                    }
                }
            },
            |key, generation| {
                let Some(namespace_key) = NamespaceRoute::namespace_key_of(key) else {
                    return Ok(ControlFlow::Continue(()));
                };
                // The exact suffix is evidence even if it does not spell a canonical namespace ID.
                let ControlFlow::Continue(held) = ScopedFamilyTable::with_name(
                    generation,
                    FamilyRole::Namespaces,
                    memory,
                    &mut || checked_checkpoint(&mut || checkpoint()),
                    |table, _| {
                        let mut held = false;
                        reader.visit(table, namespace_key, &mut |_, _| {
                            held = true;
                            ControlFlow::Break(())
                        })?;
                        Ok(ControlFlow::Continue(held))
                    },
                )?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                if !held {
                    review.dangling = review.dangling.saturating_add(1);
                }
                Ok(ControlFlow::Continue(()))
            },
        )?
    else {
        return Ok(ControlFlow::Break(()));
    };
    review.dangling = review.dangling.saturating_add(inactive);
    review_active_routes(reader, active, memory, checkpoint, fenced, review)
}

fn review_active_routes(
    reader: &(impl StoreRead + ?Sized),
    active: impl Iterator<Item = FamilyGeneration> + Clone,
    memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    mut fenced: impl FnMut(NamespaceId, FamilyGeneration) -> Result<ControlFlow<(), bool>, JournalError>,
    mut review: RouteReview,
) -> Result<ControlFlow<(), RouteReview>, JournalError> {
    for generation in active {
        let mut previous = None;
        let ControlFlow::Continue(ControlFlow::Continue(())) = ScopedFamilyTable::with_name(
            generation,
            FamilyRole::Namespaces,
            memory,
            &mut || checked_checkpoint(&mut || checkpoint()),
            |table, _| {
                visit_prepared_range::<{ 2 * keys::NAMESPACE_KEY_LEN }, _, (), _>(
                    reader,
                    table,
                    (Bound::Unbounded, Bound::Unbounded),
                    memory,
                    checkpoint,
                    |key, _| {
                        Ok(match namespace_of_source_key(key) {
                            Ok(namespace) => PreparedRow::Deliver(namespace),
                            Err(_) => PreparedRow::SkipRow,
                        })
                    },
                    |namespace| {
                        if previous.replace(namespace) == Some(namespace) {
                            return Ok(ControlFlow::Continue(()));
                        }
                        let ControlFlow::Continue(fenced) = fenced(namespace, generation)? else {
                            return Ok(ControlFlow::Break(()));
                        };
                        if fenced {
                            // A fenced header is raw evidence. Its route was withdrawn on purpose.
                            return Ok(ControlFlow::Continue(()));
                        }
                        match namespace_generation(reader, namespace) {
                            Err(JournalError::NamespaceRouteMissing) => {
                                review.missing = review.missing.saturating_add(1);
                            }
                            Ok(routed) if routed == generation => {}
                            Ok(_) => {
                                review
                                    .refused
                                    .get_or_insert(LayoutDirectoryError::Integrity { version: 1 });
                            }
                            Err(JournalError::NamespaceRouteRefused { source }) => {
                                review.refused.get_or_insert(source);
                            }
                            Err(source) => return Err(source),
                        }
                        Ok(ControlFlow::Continue(()))
                    },
                )
            },
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
    }
    Ok(ControlFlow::Continue(review))
}

/// The bytes the route of `namespace` contributes to the accounting.
pub(crate) fn route_bytes_of(namespace: NamespaceId) -> u64 {
    route_bytes(&route_key(namespace))
}

#[cfg(test)]
mod tests {
    use precision_binary_model::InputIdentity;
    use precision_resource_bounds::ResourceBounds;
    use precision_store::Store;
    use precision_store_redb::RedbStore;

    use super::*;

    #[test]
    fn a_stable_route_review_still_validates_an_unreferenced_fence() {
        let directory = tempfile::tempdir().unwrap();
        let store = RedbStore::open(&directory.path().join("routes.redb")).unwrap();
        let mut writer = store.write().unwrap();
        let target = InputIdentity::from_digest([0x52; 32]);
        let key = NamespaceFence::key_array(target.digest(), FamilyGeneration::FIRST);
        writer.put(STATE_TABLE, &key, &[7]).unwrap();
        writer.commit().unwrap();

        let reader = store.read().unwrap();
        assert!(reader.has_stable_read_view());
        let bounds = ResourceBounds::builder().pass_memory_bytes(400).build();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(160).unwrap();
        let refused = review_routes(&reader, std::iter::empty(), &memory, &|| Ok(()));
        assert!(matches!(
            refused,
            Err(JournalError::NamespaceFenceRefused {
                source: LayoutDirectoryError::UnknownVersion { version: 7 },
            })
        ));
        assert_eq!(memory.retained_bytes(), 160);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
