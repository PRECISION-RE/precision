use std::{fmt, ops::ControlFlow};

use precision_claims::NamespaceId;
use precision_resource_bounds::{
    DetachedMemoryReservation, MemoryDetachError, MemoryReservation, ResourceAdmission,
    ScopedMemory,
};
use precision_store::StoreRead;

use super::cursor::namespace_from_digest;
use super::editions::ScopedOutcome;
use super::keys::NAMESPACE_KEY_LEN;
use super::read_catalog_verification;
use crate::derived::isolation_buffer::{
    capacity_bytes, grow_admitted_backing, grow_projection_checked,
};
use crate::derived::projection_entry;
use crate::{
    DerivedError, FamilyGeneration, JournalError, NamespaceUnverified, UnverifiedFigure,
    UnverifiedOperation,
};

mod inline;

use inline::InlineOutcomes;

#[expect(
    clippy::large_enum_variant,
    reason = "the inline rows exist to avoid an allocation; their storage is admitted at its size"
)]
enum OpeningEntries {
    Empty,
    Inline(InlineOutcomes),
    Many(Vec<NamespaceUnverified>),
}

const INLINE_FRAME: u64 = (size_of::<OpeningEntries>() - InlineOutcomes::STORAGE_PAYLOAD) as u64;
const VECTOR_FRAME: u64 = size_of::<Vec<NamespaceUnverified>>() as u64;

impl OpeningEntries {
    fn iter(&self) -> impl Iterator<Item = NamespaceUnverified> + '_ {
        let (inline, many) = match self {
            Self::Empty => (None, &[][..]),
            Self::Inline(inline) => (Some(inline), &[][..]),
            Self::Many(entries) => (None, entries.as_slice()),
        };
        inline
            .into_iter()
            .flat_map(InlineOutcomes::fields)
            .map(|(namespace, scope)| scope.with_namespace(*namespace))
            .chain(many.iter().copied())
    }
}

/// Compact outcome rows held on the current catalogue account.
pub(super) struct ScopedCatalogueOutcomes<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    entries: OpeningEntries,
    custody: Option<MemoryReservation<'memory, 'resources, A>>,
}

impl<'memory, 'resources, A> ScopedCatalogueOutcomes<'memory, 'resources, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    pub(super) const fn new() -> Self {
        Self {
            entries: OpeningEntries::Empty,
            custody: None,
        }
    }

    pub(super) fn retain_scopes(
        &mut self,
        memory: &'memory ScopedMemory<'resources, A>,
        namespace: NamespaceId,
        offered: &[ScopedOutcome],
    ) -> Result<ControlFlow<()>, JournalError> {
        retain_scopes(
            &mut self.entries,
            &mut self.custody,
            memory,
            namespace.identity_ref().digest(),
            offered,
            None,
        )
    }

    pub(super) fn order(&mut self) {
        match &mut self.entries {
            OpeningEntries::Empty => {}
            OpeningEntries::Inline(inline) => inline.order(),
            OpeningEntries::Many(entries) => entries.sort_unstable(),
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        matches!(self.entries, OpeningEntries::Empty)
    }

    pub(super) fn metadata_verified(&self) -> bool {
        let blocks = |operation| {
            matches!(
                operation,
                UnverifiedOperation::HeaderValidation | UnverifiedOperation::AttestationRow
            )
        };
        match &self.entries {
            OpeningEntries::Empty => true,
            OpeningEntries::Inline(inline) => {
                !inline.fields().any(|(_, scope)| blocks(scope.fields().0))
            }
            OpeningEntries::Many(entries) => !entries.iter().any(|entry| blocks(entry.operation)),
        }
    }

    pub(super) fn visit_fields(
        &self,
        memory: &ScopedMemory<'_, A>,
        mut visit: impl FnMut(
            &NamespaceId,
            UnverifiedOperation,
            u64,
            UnverifiedFigure,
        ) -> Result<ControlFlow<()>, JournalError>,
    ) -> Result<ControlFlow<()>, JournalError> {
        let (iterator, entry) = match &self.entries {
            OpeningEntries::Empty => (0, size_of::<&NamespaceId>()),
            OpeningEntries::Inline(inline) => (
                size_of_val(&inline.fields()),
                size_of::<(&NamespaceId, ScopedOutcome)>(),
            ),
            OpeningEntries::Many(entries) => {
                (size_of_val(&entries.iter()), size_of::<&NamespaceId>())
            }
        };
        let bytes = (iterator + entry + size_of_val(&visit)) as u64;
        let frame = memory.reserve(bytes);
        if projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _frame = frame.map_err(Into::<DerivedError>::into)?;
        match &self.entries {
            OpeningEntries::Empty => {}
            OpeningEntries::Inline(inline) => {
                for (namespace, scope) in inline.fields() {
                    let (operation, limit, figure) = scope.fields();
                    if visit(namespace, operation, limit, figure)?.is_break() {
                        return Ok(ControlFlow::Break(()));
                    }
                }
            }
            OpeningEntries::Many(entries) => {
                for entry in entries {
                    if visit(&entry.namespace, entry.operation, entry.limit, entry.figure)?
                        .is_break()
                    {
                        return Ok(ControlFlow::Break(()));
                    }
                }
            }
        }
        Ok(ControlFlow::Continue(()))
    }
}

/// Original verified opening outcomes and their detached account.
pub(crate) struct OpeningOutcomes {
    entries: OpeningEntries,
    _custody: Option<DetachedMemoryReservation>,
}

struct OpeningTransfer<Admission: std::error::Error + 'static> {
    entries: OpeningEntries,
    detached: Result<DetachedMemoryReservation, MemoryDetachError<Admission>>,
}

impl OpeningOutcomes {
    pub(crate) fn is_empty(&self) -> bool {
        matches!(self.entries, OpeningEntries::Empty)
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = NamespaceUnverified> + '_ {
        self.entries.iter()
    }

    #[cfg(test)]
    pub(in crate::derived::storage) fn owned_outcome_bytes(&self) -> u64 {
        match &self.entries {
            OpeningEntries::Empty => 0,
            OpeningEntries::Inline(inline) => INLINE_FRAME + inline.retained_payload(),
            OpeningEntries::Many(entries) => {
                VECTOR_FRAME + (entries.capacity() * size_of::<NamespaceUnverified>()) as u64
            }
        }
    }
}

impl fmt::Debug for OpeningOutcomes {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_list().entries(self.iter()).finish()
    }
}

/// Keeps a completed catalogue's ordered outcomes on their original account.
pub(crate) fn read_opening_outcomes<A>(
    reader: &impl StoreRead,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &crate::OpeningCheckpoint<'_>,
    invalid_root: &mut Option<FamilyGeneration>,
) -> Result<ControlFlow<(), Option<OpeningOutcomes>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    type ProjectionReply = Result<ControlFlow<()>, precision_wire_model::ProjectionError>;

    let mut collected = ScopedCatalogueOutcomes::new();
    let verified = read_catalog_verification(
        reader,
        memory,
        checkpoint,
        invalid_root,
        |namespace, scopes, incoming| {
            if projection_entry()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            retain_scopes(
                &mut collected.entries,
                &mut collected.custody,
                memory,
                namespace,
                scopes,
                incoming,
            )
        },
    )?;
    match verified {
        ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
        ControlFlow::Continue(false) => return Ok(ControlFlow::Continue(None)),
        ControlFlow::Continue(true) => {}
    }
    collected.order();
    let Some(custody) = collected.custody.as_mut() else {
        return Ok(ControlFlow::Continue(Some(OpeningOutcomes {
            entries: collected.entries,
            _custody: None,
        })));
    };

    // The original detach reply moves into the opening result. Only the
    // pending raw checkpoint can coexist with that reply.
    let projection = size_of::<ProjectionReply>();
    let admission = size_of::<Result<MemoryReservation<'_, '_, A>, A::Error>>() + projection;
    let detach = size_of::<MemoryReservation<'_, '_, A>>() + size_of::<OpeningTransfer<A::Error>>()
        - size_of::<OpeningEntries>()
        + projection;
    let transfer = size_of::<MemoryReservation<'_, '_, A>>() + size_of::<OpeningOutcomes>()
        - size_of::<OpeningEntries>();
    let bytes = admission.max(detach).max(transfer);
    let detachment = memory.reserve(bytes as u64);
    match precision_wire_model::projection_checkpoint() {
        Ok(ControlFlow::Continue(())) => {}
        Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
        Err(source) => {
            drop(detachment);
            return Err(DerivedError::from(source).into());
        }
    }
    let _detachment = detachment.map_err(Into::<DerivedError>::into)?;
    let detached = custody.detach();
    // A stopped or unwound checkpoint releases the entries before their debit.
    let transfer = OpeningTransfer {
        entries: collected.entries,
        detached,
    };
    match precision_wire_model::projection_checkpoint() {
        Ok(ControlFlow::Continue(())) => {}
        Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
        Err(source) => return Err(DerivedError::from(source).into()),
    }
    let OpeningTransfer { entries, detached } = transfer;
    let detached = detached
        .map_err(|source| JournalError::OpeningOutcomeDetach(source.map_admission(Into::into)))?;
    Ok(ControlFlow::Continue(Some(OpeningOutcomes {
        entries,
        _custody: Some(detached),
    })))
}

#[expect(
    clippy::expect_used,
    clippy::unreachable,
    reason = "the first scope installs the collection together with its custody"
)]
fn retain_scopes<'memory, 'resources, A>(
    entries: &mut OpeningEntries,
    custody: &mut Option<MemoryReservation<'memory, 'resources, A>>,
    memory: &'memory ScopedMemory<'resources, A>,
    namespace: &[u8; NAMESPACE_KEY_LEN],
    offered: &[ScopedOutcome],
    incoming: Option<(MemoryReservation<'memory, 'resources, A>, u64)>,
) -> Result<ControlFlow<()>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let Some((first, remaining)) = offered.split_first() else {
        return Ok(ControlFlow::Continue(()));
    };
    let offered = if matches!(entries, OpeningEntries::Empty) {
        let first_scope = INLINE_FRAME + InlineOutcomes::first_payload(first);
        let (mut admitted, retire) = if let Some((mut prepared, bytes)) = incoming {
            if bytes < first_scope
                && grow_projection_checked(&mut prepared, first_scope - bytes)?.is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            (prepared, bytes.saturating_sub(first_scope))
        } else {
            let fresh = memory.reserve(first_scope);
            if projection_entry()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            (fresh.map_err(Into::<DerivedError>::into)?, 0)
        };
        *entries = OpeningEntries::Inline(InlineOutcomes::first(
            namespace_from_digest(namespace),
            *first,
        ));
        if retire != 0 {
            let released = admitted.shrink(retire);
            debug_assert!(released);
        }
        *custody = Some(admitted);
        remaining
    } else {
        offered
    };
    let grant = custody
        .as_mut()
        .expect("the opening collection is admitted");
    for scope in offered {
        match entries {
            OpeningEntries::Empty => unreachable!("a nonempty scope initializes the collection"),
            OpeningEntries::Inline(inline) => {
                match inline.push(namespace, *scope, grant)? {
                    ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
                    ControlFlow::Continue(true) => continue,
                    ControlFlow::Continue(false) => {}
                }
                // Keep the same backing growth steps as the steady-state collector.
                let count = (inline.len() + 1).next_power_of_two();
                let bytes = crate::derived::accounting::add(
                    capacity_bytes::<NamespaceUnverified>(count)?,
                    VECTOR_FRAME,
                )?;
                if grow_projection_checked(grant, bytes)?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                let mut many = Vec::new();
                if let Err(source) = many.try_reserve_exact(count) {
                    let released = grant.shrink(bytes);
                    debug_assert!(released);
                    return Err(JournalError::IsolationDiagnosticAllocation(source));
                }
                debug_assert_eq!(many.capacity(), count);
                many.extend(
                    inline
                        .fields()
                        .map(|(namespace, scope)| scope.with_namespace(*namespace)),
                );
                many.push(scope.with_namespace(namespace_from_digest(namespace)));
                let retired = INLINE_FRAME + inline.retained_payload();
                *entries = OpeningEntries::Many(many);
                let released = grant.shrink(retired);
                debug_assert!(released);
            }
            OpeningEntries::Many(many) => {
                if !many.iter().any(|entry| {
                    entry.namespace.identity_ref().digest() == namespace
                        && (entry.operation, entry.limit, entry.figure) == scope.fields()
                }) {
                    if grow_admitted_backing(many, grant)?.is_break() {
                        return Ok(ControlFlow::Break(()));
                    }
                    many.push(scope.with_namespace(namespace_from_digest(namespace)));
                }
            }
        }
    }
    Ok(ControlFlow::Continue(()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_binary_model::InputIdentity;
    use precision_resource_bounds::ResourceBounds;

    #[test]
    fn opening_outcomes_retain_repeated_scopes_across_three_namespaces() {
        let outcomes = [
            ScopedOutcome::new(
                UnverifiedOperation::AttestationRow,
                418,
                UnverifiedFigure::Exact(419),
            ),
            ScopedOutcome::new(
                UnverifiedOperation::HeaderValidation,
                418,
                UnverifiedFigure::LowerBound(479),
            ),
            ScopedOutcome::new(
                UnverifiedOperation::RowValidation,
                418,
                UnverifiedFigure::Exact(420),
            ),
        ];
        let bounds = ResourceBounds::builder().pass_memory_bytes(418).build();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(128).unwrap();
        let mut stored = ScopedCatalogueOutcomes::new();
        let mut expected = Vec::new();
        for index in (0..3_u8).rev() {
            let namespace =
                NamespaceId::new(InputIdentity::from_digest([index; NAMESPACE_KEY_LEN]));
            assert!(
                stored
                    .retain_scopes(&memory, namespace, &outcomes)
                    .unwrap()
                    .is_continue()
            );
            expected.extend(outcomes.iter().map(|scope| scope.with_namespace(namespace)));
        }
        for index in 0..3_u8 {
            let namespace =
                NamespaceId::new(InputIdentity::from_digest([index; NAMESPACE_KEY_LEN]));
            let before = memory.retained_bytes();
            assert!(
                stored
                    .retain_scopes(&memory, namespace, &outcomes)
                    .unwrap()
                    .is_continue()
            );
            assert_eq!(memory.retained_bytes(), before);
        }
        stored.order();
        expected.sort_unstable();
        assert!(stored.entries.iter().eq(expected));
        assert!(matches!(stored.entries, OpeningEntries::Inline(_)));
        drop(stored);
        assert_eq!(memory.retained_bytes(), 128);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn opening_outcomes_keep_distinct_compact_scope_slots_under_original_admission() {
        use crate::derived::storage::editions::INLINE_OUTCOMES;

        let bounds = ResourceBounds::builder().pass_memory_bytes(418).build();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(128).unwrap();
        let mut stored = ScopedCatalogueOutcomes::new();
        let expected: Vec<_> = (0..3_u8)
            .rev()
            .flat_map(|index| {
                let namespace =
                    NamespaceId::new(InputIdentity::from_digest([index; NAMESPACE_KEY_LEN]));
                (0..INLINE_OUTCOMES).rev().map(move |slot| {
                    let bytes = 419 + (u64::from(index) * INLINE_OUTCOMES as u64) + slot as u64;
                    let figure = if slot % 2 == 0 {
                        UnverifiedFigure::Exact(bytes)
                    } else {
                        UnverifiedFigure::LowerBound(bytes)
                    };
                    ScopedOutcome::new(UnverifiedOperation::RowValidation, 418, figure)
                        .with_namespace(namespace)
                })
            })
            .collect();
        for outcome in &expected {
            let scope = ScopedOutcome::from_outcome(*outcome);
            assert!(
                stored
                    .retain_scopes(&memory, outcome.namespace, &[scope])
                    .unwrap()
                    .is_continue()
            );
            let before = memory.retained_bytes();
            assert!(
                stored
                    .retain_scopes(&memory, outcome.namespace, &[scope])
                    .unwrap()
                    .is_continue()
            );
            assert_eq!(memory.retained_bytes(), before);
        }
        stored.order();
        let mut expected = expected;
        expected.sort_unstable();
        assert!(matches!(stored.entries, OpeningEntries::Inline(_)));
        assert!(stored.entries.iter().eq(expected));
        drop(stored);
        assert_eq!(memory.retained_bytes(), 128);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn opening_outcomes_spill_when_distinct_wide_scope_slots_are_full() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let namespace = NamespaceId::new(InputIdentity::from_digest([0; NAMESPACE_KEY_LEN]));
        let mut stored = ScopedCatalogueOutcomes::new();
        let mut expected = Vec::new();
        for figure in (0..9).rev() {
            let limit = u64::from(u16::MAX) + 1;
            let scope = ScopedOutcome::new(
                UnverifiedOperation::RowValidation,
                limit,
                UnverifiedFigure::Exact(figure),
            );
            assert!(
                stored
                    .retain_scopes(&memory, namespace, &[scope])
                    .unwrap()
                    .is_continue()
            );
            expected.push(scope.with_namespace(namespace));
        }
        stored.order();
        expected.sort_unstable();
        assert!(stored.entries.iter().eq(expected));
        assert!(matches!(stored.entries, OpeningEntries::Many(_)));
        drop(stored);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn opening_outcomes_share_namespace_keys_then_spill_without_losing_order() {
        let outcomes = [
            ScopedOutcome::new(
                UnverifiedOperation::AttestationRow,
                417,
                UnverifiedFigure::Exact(418),
            ),
            ScopedOutcome::new(
                UnverifiedOperation::HeaderValidation,
                417,
                UnverifiedFigure::LowerBound(449),
            ),
        ];
        for (limit, count) in [(400, 3_u8), (4096, 6_u8)] {
            let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
            let memory = ScopedMemory::new(&bounds);
            let sibling = memory.reserve(128).unwrap();
            let mut stored = ScopedCatalogueOutcomes::new();
            for index in (0..count).rev() {
                let namespace =
                    NamespaceId::new(InputIdentity::from_digest([index; NAMESPACE_KEY_LEN]));
                let before = memory.retained_bytes();
                assert!(
                    stored
                        .retain_scopes(&memory, namespace, &outcomes)
                        .unwrap()
                        .is_continue()
                );
                let retained = memory.retained_bytes();
                if count == 3 && index < count - 1 {
                    assert_eq!(
                        retained - before,
                        (size_of::<NamespaceId>() + outcomes.len()) as u64
                    );
                }
                assert!(
                    stored
                        .retain_scopes(&memory, namespace, &outcomes)
                        .unwrap()
                        .is_continue()
                );
                assert_eq!(memory.retained_bytes(), retained);
            }
            stored.order();
            let expected: Vec<_> = (0..count)
                .flat_map(|index| {
                    let namespace =
                        NamespaceId::new(InputIdentity::from_digest([index; NAMESPACE_KEY_LEN]));
                    [
                        outcomes[1].with_namespace(namespace),
                        outcomes[0].with_namespace(namespace),
                    ]
                })
                .collect();
            assert!(stored.entries.iter().eq(expected));
            assert_eq!(
                matches!(stored.entries, OpeningEntries::Inline(_)),
                count == 3
            );
            if let OpeningEntries::Many(entries) = &stored.entries {
                assert!(entries.capacity().is_power_of_two());
            }
            drop(stored);
            assert_eq!(memory.retained_bytes(), 128);
            drop(sibling);
            assert_eq!(memory.retained_bytes(), 0);
        }
    }
}
