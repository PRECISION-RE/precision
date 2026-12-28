use std::cell::Cell;
use std::ops::{ControlFlow, Range};

use precision_claims::{Claim, ClaimId, Element};
use precision_resource_bounds::ResourceAdmission;
use precision_resource_bounds::{MemoryReservation, ScopedMemory};
use precision_store::{SnapshotValues, StoreError, StoreRead, TableName, VisitOutcome};

use super::index_key::{EditionIndexKey, EditionIndexKeyError};
use super::index_key_bytes::ReservedIndexKey;
use super::item_key::{EditionItemKey, EditionItemKeyBytes, EditionItemKeyError};
use super::location::EditionLocation;
use super::source_key::EditionSourceKey;
use crate::JournalError;
use crate::derived::accounting::add;
use crate::derived::error::StoredClaimCheck;
use crate::derived::storage::RowKind;
use crate::derived::storage::keys::NAMESPACE_KEY_LEN;
use crate::derived::storage::stored_row::{read_exact_claim_index_in_backend_reply, row_failure};
use crate::derived::{DerivedError, FamilyTables};

const VISIT_REPLY_BYTES: usize = size_of::<Result<VisitOutcome, StoreError>>();
const INDEX_RESPONSE_BYTES: usize = size_of::<Option<Result<ControlFlow<()>, JournalError>>>();

/// Validates both exact claim indexes without copying either stored row.
///
/// # Errors
/// Missing rows, original key/value causes, cumulative admission or backend refusal.
pub(super) fn validate_indexes<A>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    source: EditionSourceKey<'_>,
    claim: &[u8; NAMESPACE_KEY_LEN],
    element: &Element,
    memory: &ScopedMemory<'_, A>,
) -> Result<u64, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let frame_bytes = (size_of::<Option<Result<u64, DerivedError>>>()
        + size_of::<EditionIndexKeyError>()
        + size_of::<(u64, u64)>()) as u64;
    let _frame = memory
        .reserve(frame_bytes)
        .map_err(Into::<DerivedError>::into)?;
    let owner_bytes = validate_owner(reader, tables, source, claim, memory)?;
    let element = ReservedIndexKey::element_digest(source, claim, element, memory)?;
    let element_bytes = validate_index(reader, tables.elements()?, &element, source, claim)?;
    Ok(add(owner_bytes, element_bytes)?)
}

/// Resolves the original Element span after owner validation on the same stable view.
pub(super) fn validate_stored_element_indexes<A>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    source: EditionSourceKey<'_>,
    claim: &[u8; NAMESPACE_KEY_LEN],
    (item, span): (&[u8], &Range<usize>),
    memory: &ScopedMemory<'_, A>,
) -> Result<u64, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let owner_bytes = validate_owner(reader, tables, source, claim, memory)?;
    let bytes = precision_wire_model::checked_workspace_size(
        0,
        &[
            size_of::<(u64, u64)>(),
            size_of::<Result<u64, JournalError>>(),
            size_of::<Option<Result<ReservedIndexKey<'_, '_, A>, DerivedError>>>(),
            size_of::<Result<ReservedIndexKey<'_, '_, A>, DerivedError>>(),
            size_of::<Result<VisitOutcome, precision_store::StoreError>>(),
            size_of::<(&[u8], &[u8], Option<&[u8]>, Range<usize>)>(),
            size_of::<MemoryReservation<'_, '_, A>>(),
        ],
    )
    .map_err(DerivedError::from)?;
    let _frame = memory.reserve(bytes).map_err(Into::<DerivedError>::into)?;
    let mut element = None;
    let visited = reader.visit(tables.items()?, item, &mut |key, value| {
        element = Some(if key == item {
            value
                .get(span.clone())
                .ok_or_else(|| DerivedError::UnaccountedIndexRow {
                    namespace: source.namespace(),
                })
                .and_then(|bytes| {
                    ReservedIndexKey::element_from_stored_digest(source, claim, bytes, memory)
                })
        } else {
            Err(DerivedError::RowKeyMismatch {
                namespace: source.namespace(),
            })
        });
        ControlFlow::Continue(())
    })?;
    if !matches!(visited, VisitOutcome::Exhausted) {
        return Err(DerivedError::UnaccountedIndexRow {
            namespace: source.namespace(),
        }
        .into());
    }
    let element = element.ok_or_else(|| DerivedError::UnaccountedIndexRow {
        namespace: source.namespace(),
    })??;
    let element_bytes = validate_index(reader, tables.elements()?, &element, source, claim)?;
    Ok(add(owner_bytes, element_bytes)?)
}

/// A checkpoint may return an earlier model refusal, even one for an unrelated Claim.
/// Only a failure from the inspected item can be bound to the index that selected it.
fn observe_checkpoint<'a>(
    checkpoint: &'a dyn Fn() -> Result<(), JournalError>,
    refused: &'a Cell<bool>,
) -> impl Fn() -> Result<(), JournalError> + 'a {
    move || {
        let outcome = checkpoint();
        if outcome.is_err() {
            refused.set(true);
        }
        outcome
    }
}

/// Requires a canonical claim's identifier and actual semantic element for a reverse index row.
pub(super) fn require_indexed_claim<A>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    source: &EditionLocation,
    (claim, encoded_element): (&[u8; 32], Option<&[u8]>),
    candidate_claims: &[Claim],
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
) -> Result<ControlFlow<()>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let compact = candidate_claims.is_empty()
        && reader.has_stable_read_view()
        && memory.admission().live_memory_admission_is_passive();
    if compact && let Some(values) = reader.exact_value_reads() {
        return require_exact_value_indexed_claim(
            values,
            tables,
            source,
            (claim, encoded_element),
            memory,
            checkpoint,
        );
    }
    let refused = Cell::new(false);
    let observed = observe_checkpoint(checkpoint, &refused);
    let frame = memory
        .reserve(
            index_lookup_bytes::<A>() + (size_of_val(&refused) + size_of_val(&observed)) as u64,
        )
        .map_err(Into::<DerivedError>::into)?;
    let key = EditionItemKeyBytes::for_claim(source, claim);
    let mut checked: Option<Result<ControlFlow<()>, JournalError>> = None;
    let mut exact_key = false;
    let visited = reader.visit(tables.items()?, key.as_slice(), &mut |stored_key, value| {
        exact_key = stored_key == key.as_slice();
        checked = Some((|| {
            if compact && exact_key {
                let pending = INDEX_RESPONSE_BYTES - size_of::<Option<()>>();
                return verify_exact_indexed_claim::<A, { VISIT_REPLY_BYTES as u64 }>(
                    value,
                    &source.namespace,
                    (claim, encoded_element),
                    &frame,
                    &observed,
                    pending,
                );
            }
            let ControlFlow::Continue(actual) = super::claim_source::open_validated_claim(
                value,
                Some((claim, candidate_claims)),
                frame.workspace(),
                &observed,
            )?
            else {
                return Ok(ControlFlow::Break(()));
            };
            {
                let ControlFlow::Continue(id) = actual.id()? else {
                    return Ok(ControlFlow::Break(()));
                };
                if id.digest() != claim {
                    return Err(DerivedError::RowKeyMismatch {
                        namespace: source.namespace,
                    }
                    .into());
                }
            }
            if let Some(encoded) = encoded_element {
                match actual.matches_element(encoded)? {
                    ControlFlow::Continue(true) => {}
                    ControlFlow::Continue(false) => {
                        return Err(row_failure(EditionIndexKeyError::Element).into());
                    }
                    ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
                }
            }
            Ok(ControlFlow::Continue(()))
        })());
        ControlFlow::Continue(())
    });
    let outcome = match checked {
        Some(Err(cause))
            if exact_key && !refused.get() && matches!(&visited, Ok(VisitOutcome::Exhausted)) =>
        {
            return Err(StoredClaimCheck::Index.bind(cause, claim, || {
                (
                    source.namespace,
                    tables.generation(),
                    source.edition.identity(),
                )
            }));
        }
        Some(outcome) => outcome?,
        None => {
            visited?;
            return Err(DerivedError::UnaccountedIndexRow {
                namespace: source.namespace,
            }
            .into());
        }
    };
    if outcome.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    visited?;
    Ok(ControlFlow::Continue(()))
}

fn index_lookup_bytes<A: ResourceAdmission + ?Sized>() -> u64 {
    let identity = size_of::<Result<ControlFlow<(), ClaimId>, JournalError>>();
    let element = size_of::<Result<ControlFlow<(), bool>, JournalError>>();
    let delivery = INDEX_RESPONSE_BYTES + VISIT_REPLY_BYTES;
    // The point visitor writes its terminal response only after it has
    // consumed the identifier and element verdicts. The backend result
    // can then coexist with the terminal response and exact-key flag.
    let reply = delivery.max(identity).max(element);
    (size_of::<EditionItemKeyBytes>()
        + size_of::<&[Claim]>()
        + size_of::<MemoryReservation<'_, '_, A>>()
        + reply
        + size_of::<bool>()) as u64
}

fn require_exact_value_indexed_claim<A>(
    values: &dyn SnapshotValues,
    tables: &FamilyTables,
    source: &EditionLocation,
    (claim, element): (&[u8; NAMESPACE_KEY_LEN], Option<&[u8]>),
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
) -> Result<ControlFlow<()>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    type KeyInputs<'key> = (&'key EditionLocation, &'key [u8; NAMESPACE_KEY_LEN]);
    type Checked = Option<Result<ControlFlow<()>, JournalError>>;
    const BACKEND_REPLY: u64 = size_of::<Result<(), StoreError>>() as u64;

    let refused = Cell::new(false);
    let observed = observe_checkpoint(checkpoint, &refused);
    let response = size_of::<Checked>();
    let selection = size_of::<Option<KeyInputs<'_>>>()
        + size_of::<EditionItemKeyBytes>()
        + size_of::<&mut dyn FnMut(&[u8])>();
    let resident = size_of::<MemoryReservation<'_, '_, A>>()
        + size_of_val(&refused)
        + size_of_val(&observed)
        + size_of::<&Cell<Option<KeyInputs<'_>>>>()
        + response;
    let admission = memory.reserve((resident + selection) as u64 + BACKEND_REPLY);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let mut frame = admission.map_err(Into::<DerivedError>::into)?;
    let pending = Cell::new(Some((source, claim)));
    let mut checked: Checked = None;
    let mut supply = |lookup: &mut dyn FnMut(&[u8])| {
        if let Some((source, claim)) = pending.take() {
            let key = EditionItemKeyBytes::for_claim(source, claim);
            lookup(key.as_slice());
        }
    };
    let stored = values.visit_value_with_key(tables.items()?, &mut supply, &mut |bytes| {
        if let Some(result) = &checked {
            if matches!(result, Ok(ControlFlow::Continue(()))) {
                checked = Some(Err(DerivedError::UnreportedSourceInspection.into()));
            }
            return;
        }
        if pending.get().is_some() {
            checked = Some(Err(DerivedError::UnreportedSourceInspection.into()));
            return;
        }
        // The supplier's key and its argument payload have retired.
        // The exact borrowed value now enters the usual checked Claim.
        let retired = frame.shrink(selection as u64);
        debug_assert!(retired);
        checked = Some(verify_exact_indexed_claim::<A, BACKEND_REPLY>(
            bytes,
            &source.namespace,
            (claim, element),
            &frame,
            &observed,
            response - size_of::<Option<()>>(),
        ));
    });
    match checked {
        Some(Err(cause)) if stored.is_ok() && !refused.get() => {
            Err(StoredClaimCheck::Index.bind(cause, claim, || {
                (
                    source.namespace,
                    tables.generation(),
                    source.edition.identity(),
                )
            }))
        }
        Some(outcome) => {
            let outcome = outcome?;
            if outcome.is_continue() {
                stored?;
            }
            Ok(outcome)
        }
        None => {
            stored?;
            Err(DerivedError::UnaccountedIndexRow {
                namespace: source.namespace,
            }
            .into())
        }
    }
}

/// Checks a reverse row using the same scoped Claim source as the forward index.
fn verify_exact_indexed_claim<A, const BACKEND_REPLY: u64>(
    bytes: &[u8],
    namespace: &precision_claims::NamespaceId,
    (digest, expected): (&[u8; 32], Option<&[u8]>),
    frame: &MemoryReservation<'_, '_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    pending: usize,
) -> Result<ControlFlow<()>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let mut checkpoint = checkpoint;
    if crate::derived::checked_checkpoint(&mut checkpoint)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let read = read_exact_claim_index_in_backend_reply::<A, BACKEND_REPLY>(
        bytes,
        digest,
        frame,
        checkpoint,
        pending,
        expected.is_some(),
    )?;
    let ControlFlow::Continue((identity, span)) = read else {
        return Ok(ControlFlow::Break(()));
    };
    if !identity {
        return Err(DerivedError::RowKeyMismatch {
            namespace: *namespace,
        }
        .into());
    }
    if let Some(expected) = expected {
        let original = span
            .and_then(|span| bytes.get(span))
            .ok_or(DerivedError::UnreportedSourceInspection)?;
        if original != expected {
            return Err(row_failure(EditionIndexKeyError::Element).into());
        }
    }
    Ok(ControlFlow::Continue(()))
}

/// Validates one exact Claim owner index row.
///
/// # Errors
/// Missing rows, original key/value causes, cumulative admission or backend refusal.
pub(super) fn validate_owner<A>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    source: EditionSourceKey<'_>,
    claim: &[u8; NAMESPACE_KEY_LEN],
    memory: &ScopedMemory<'_, A>,
) -> Result<u64, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let _frame = memory
        .reserve(
            (size_of::<Option<Result<u64, DerivedError>>>() + size_of::<EditionIndexKeyError>())
                as u64,
        )
        .map_err(Into::<DerivedError>::into)?;
    let owner = ReservedIndexKey::owner_digest(source, claim, memory)?;
    validate_index(reader, tables.owners()?, &owner, source, claim)
}

fn validate_index<A: ResourceAdmission + ?Sized>(
    reader: &(impl StoreRead + ?Sized),
    table: TableName<'_>,
    key: &ReservedIndexKey<'_, '_, A>,
    source: EditionSourceKey<'_>,
    claim: &[u8; NAMESPACE_KEY_LEN],
) -> Result<u64, JournalError> {
    let mut checked = None;
    reader.visit(table, key.as_slice(), &mut |actual, value| {
        checked = Some((|| {
            let parsed = match key.encoded_element() {
                Some(element) => EditionIndexKey::element(actual, source, element),
                None => EditionIndexKey::owner(actual, source),
            }
            .map_err(row_failure)?;
            parsed.require_claim_digest(claim).map_err(row_failure)?;
            EditionIndexKey::require_empty_value(value).map_err(row_failure)?;
            add(actual.len() as u64, value.len() as u64)
        })());
        ControlFlow::Continue(())
    })?;
    Ok(checked.ok_or_else(|| DerivedError::MissingIndexRow {
        namespace: source.namespace(),
    })??)
}

/// Requires the exact claim-item key named by a structurally validated index.
///
/// Claim values remain opaque here; their semantic validation belongs to the item pass.
///
/// # Errors
/// An unaccounted reference, original complete-key cause, admission or backend refusal.
pub(super) fn require_indexed_item<A>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    source: EditionLocation,
    claim: &[u8],
    memory: &ScopedMemory<'_, A>,
) -> Result<u64, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let frame_bytes = (size_of::<EditionItemKeyBytes>()
        + size_of::<EditionItemKey<'_>>()
        + size_of::<EditionItemKeyError>()
        + size_of::<Option<Result<u64, DerivedError>>>()) as u64;
    let _frame = memory
        .reserve(frame_bytes)
        .map_err(Into::<DerivedError>::into)?;
    let key = EditionItemKeyBytes::new(source, RowKind::Claim, claim).map_err(row_failure)?;
    let mut checked = None;
    reader.visit(tables.items()?, key.as_slice(), &mut |actual, value| {
        checked = Some((|| {
            let parsed = EditionItemKey::read(actual, source).map_err(row_failure)?;
            if parsed.kind() != RowKind::Claim || parsed.suffix() != claim {
                return Err(DerivedError::RowKeyMismatch {
                    namespace: source.namespace,
                });
            }
            Ok(value.len() as u64)
        })());
        ControlFlow::Continue(())
    })?;
    Ok(checked.ok_or(DerivedError::UnaccountedIndexRow {
        namespace: source.namespace,
    })??)
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_binary_model::InputIdentity;
    use precision_claims::NamespaceId;
    use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
    use std::cell::Cell;

    fn caller_stop() -> JournalError {
        JournalError::ResourceAdmission(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassTimeBudget,
            limit: 3,
            attempted: 4,
        })
    }

    fn is_caller_stop(error: &JournalError) -> bool {
        matches!(
            error,
            JournalError::ResourceAdmission(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassTimeBudget,
                limit: 3,
                attempted: 4,
            })
        )
    }

    #[test]
    fn an_index_checkpoint_cannot_reassign_an_earlier_claim_refusal() {
        use crate::derived::storage::editions::tests::item_fixture::{
            item_fixture, large_comment_claim,
        };
        use crate::derived::storage::editions::tests::raw_tables::snapshot;
        use crate::derived::storage::stored_row::open_stored_checked;
        use precision_store::Store;
        use precision_wire_model::SourceFailureClass;
        use std::error::Error;

        let fixture = item_fixture();
        let reader = fixture.store.read().unwrap();
        let before = snapshot(&reader);
        let claim = fixture.claim_owner.first_chunk().unwrap();
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        assert!(reader.has_stable_read_view());
        assert!(reader.exact_value_reads().is_some());
        assert!(memory.admission().live_memory_admission_is_passive());
        let earlier =
            open_stored_checked::<Claim, _>(br#"{"other":1}"#, &memory, &|| Ok(())).unwrap_err();
        let JournalError::Derived(DerivedError::InitialStoredModelInspection {
            classification: SourceFailureClass::SemanticRejection,
            source: original,
        }) = earlier
        else {
            panic!("expected an original model refusal")
        };
        let unrelated = [large_comment_claim()];
        for candidates in [&[][..], unrelated.as_slice()] {
            let read = |checkpoint: &dyn Fn() -> Result<(), JournalError>| {
                require_indexed_claim(
                    &reader,
                    &fixture.tables,
                    &fixture.source,
                    (claim, None),
                    candidates,
                    &memory,
                    checkpoint,
                )
            };
            assert!(read(&|| Ok(())).unwrap().is_continue());
            let failure = read(&|| {
                Err(DerivedError::InitialStoredModelInspection {
                    classification: SourceFailureClass::SemanticRejection,
                    source: original.clone(),
                }
                .into())
            })
            .unwrap_err();
            let JournalError::Derived(DerivedError::InitialStoredModelInspection {
                classification: SourceFailureClass::SemanticRejection,
                source,
            }) = failure
            else {
                panic!("checkpoint acquired a different owner {failure:?}")
            };
            assert!(std::ptr::addr_eq(
                original.source().unwrap(),
                source.source().unwrap()
            ));
        }
        drop(original);
        assert_eq!(memory.retained_bytes(), 0);
        drop(reader);
        assert_eq!(snapshot(&fixture.store.read().unwrap()), before);
    }

    #[test]
    fn reverse_claim_keeps_the_caller_checkpoint_before_source_admission() {
        let bounds = ResourceBounds::builder().pass_memory_bytes(0).build();
        let memory = ScopedMemory::new(&bounds);
        let frame = memory.empty_reservation();
        let namespace = NamespaceId::new(InputIdentity::of_content(b"reverse Claim"));
        let stop = || Err(caller_stop());
        for expected in [None, Some(b"{}".as_slice())] {
            let checked = verify_exact_indexed_claim::<_, { VISIT_REPLY_BYTES as u64 }>(
                b"",
                &namespace,
                (&[0; 32], expected),
                &frame,
                &stop,
                0,
            );
            assert!(is_caller_stop(&checked.unwrap_err()));
            assert_eq!(memory.retained_bytes(), 0);
        }
    }

    #[test]
    fn reverse_claim_reports_the_original_terminal_field_checkpoint() {
        let claim = crate::derived::storage::all_kinds_candidate()
            .claims
            .into_iter()
            .next()
            .expect("fixture contains a Claim");
        let bytes = precision_project_format::encode_record(&claim).unwrap();
        let element =
            precision_project_format::encode_identity(&claim.content().element()).unwrap();
        let digest = claim.id();
        let namespace = NamespaceId::new(InputIdentity::of_content(b"reverse Claim"));
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        for expected in [None, Some(element.as_slice())] {
            let calls = Cell::new(0);
            let count = || {
                calls.set(calls.get() + 1);
                Ok(())
            };
            {
                let ControlFlow::Continue(original) =
                    super::super::claim_source::open_validated_claim(
                        &bytes,
                        Some((digest.digest(), &[])),
                        &memory,
                        &count,
                    )
                    .unwrap()
                else {
                    panic!("original claim stopped")
                };
                assert!(
                    matches!(original.id().unwrap(), ControlFlow::Continue(id) if id == digest)
                );
                if let Some(expected) = expected {
                    assert!(matches!(
                        original.matches_element(expected).unwrap(),
                        ControlFlow::Continue(true)
                    ));
                }
            }
            let terminal = calls.replace(0);
            let backend_bytes = VISIT_REPLY_BYTES as u64;
            let frame = memory.reserve(backend_bytes).unwrap();
            let verified = verify_exact_indexed_claim::<_, { VISIT_REPLY_BYTES as u64 }>(
                &bytes,
                &namespace,
                (digest.digest(), expected),
                &frame,
                &count,
                0,
            )
            .unwrap();
            assert!(verified.is_continue());
            assert_eq!(calls.replace(0), terminal);
            let stop = || {
                count()?;
                if calls.get() == terminal {
                    Err(caller_stop())
                } else {
                    Ok(())
                }
            };
            let checked = verify_exact_indexed_claim::<_, { VISIT_REPLY_BYTES as u64 }>(
                &bytes,
                &namespace,
                (digest.digest(), expected),
                &frame,
                &stop,
                0,
            );
            assert!(is_caller_stop(&checked.unwrap_err()));
            assert_eq!(calls.get(), terminal);
            assert_eq!(memory.retained_bytes(), backend_bytes);
            drop(frame);
            assert_eq!(memory.retained_bytes(), 0);
        }
    }
}
