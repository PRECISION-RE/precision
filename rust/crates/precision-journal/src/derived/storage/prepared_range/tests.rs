use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use precision_store::{Store, StoreWriter};
use precision_store_redb::RedbStore;

use super::*;

#[test]
fn an_exhausted_fixed_key_census_releases_its_cursor_beside_a_retained_outcome() {
    type Key = FixedKey<64, 32>;

    const SIBLING: u64 = 17;
    let directory = tempfile::tempdir().unwrap();
    let store = RedbStore::open(&directory.path().join("fixed-keys.redb")).unwrap();
    let table = TableName::new("fixed-keys").unwrap();
    let expected = [0x11; 64];
    let mut writer = store.write().unwrap();
    writer.put(table, &expected, b"last row").unwrap();
    writer.commit().unwrap();
    let reader = store.read().unwrap();

    let cursor = size_of::<Option<Key>>() as u64;
    let attempt = size_of::<PreparedAttempt<Key, usize>>() as u64;
    let following = attempt - FIXED_KEY_TAIL_FRAME;
    assert!(following > 0);
    let bounds = ResourceBounds::builder()
        .pass_memory_bytes(SIBLING + cursor + attempt)
        .build();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(SIBLING).unwrap();
    let checkpoints = std::cell::Cell::new(0);
    let mut retained = None;
    let walked = visit_fixed_keys::<64, 32, _>(
        &reader,
        table,
        &memory,
        &|| {
            checkpoints.set(checkpoints.get() + 1);
            Ok(())
        },
        |_| false,
        |_| DerivedError::NonCanonical.into(),
        |key| {
            assert_eq!(key, &expected);
            assert_eq!(memory.retained_bytes(), SIBLING + cursor);
            assert!(retained.is_none());
            retained = Some(memory.reserve(following).unwrap());
            Ok(ControlFlow::Continue(()))
        },
    )
    .unwrap();
    assert!(walked.is_continue());
    assert_eq!(checkpoints.get(), 2);
    assert_eq!(memory.retained_bytes(), SIBLING + following);
    drop(retained);
    assert_eq!(memory.retained_bytes(), SIBLING);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn raw_shapes_admit_overlapping_keys_and_leave_the_writer_reentrant() {
    type Key<'memory, 'resources> = RawResumeKey<'memory, 'resources, ResourceBounds>;

    const SIBLING: u64 = 17;
    const KEY_BYTES: usize = 1024;
    let directory = tempfile::tempdir().unwrap();
    let store = RedbStore::open(&directory.path().join("raw-shapes.redb")).unwrap();
    let mut writer = store.write().unwrap();
    let table = TableName::new("raw-shapes").unwrap();
    let first = [0x11; KEY_BYTES];
    let second = [0x22; KEY_BYTES];
    writer.put(table, &first, b"first").unwrap();
    writer.put(table, &second, b"second").unwrap();

    let cursor = prepared_cursor_bytes::<Key<'_, '_>, usize>();
    let attempt = (size_of::<PreparedAttempt<((Key<'_, '_>, usize), PreparedDelivery<usize>)>>()
        - size_of::<PreparedDelivery<usize>>()) as u64;
    let key_backing = Key::overflow_bytes(KEY_BYTES).unwrap();
    let exact = SIBLING + cursor + attempt + 2 * key_backing;
    for limit in [exact - 1, exact] {
        let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(SIBLING).unwrap();
        let mut delivered = 0;
        let walked = visit_raw_shapes::<_, std::convert::Infallible, _>(
            &writer,
            table,
            &memory,
            &|| {
                writer.visit(table, &first, &mut |_, _| ControlFlow::Break(()))?;
                Ok(())
            },
            |_, length| Ok(PreparedRow::Deliver(length)),
            |key, length| {
                let expected = [(&first, 5), (&second, 6)][delivered];
                assert_eq!(key, expected.0);
                assert_eq!(length, expected.1);
                let mut found = false;
                writer.visit(table, key, &mut |_, value| {
                    found = value.len() == length;
                    ControlFlow::Break(())
                })?;
                assert!(found);
                assert_eq!(memory.retained_bytes(), SIBLING + cursor + key_backing);
                delivered += 1;
                Ok(ControlFlow::Continue(()))
            },
        );
        if limit < exact {
            assert!(
                matches!(walked, Err(JournalError::Derived(DerivedError::Bound(
                ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: actual, attempted }
            ))) if actual == limit && attempted == exact)
            );
            assert_eq!(delivered, 1);
        } else {
            assert!(matches!(
                walked,
                Ok(ControlFlow::Continue(ControlFlow::Continue(())))
            ));
            assert_eq!(delivered, 2);
        }
        assert_eq!(memory.retained_bytes(), SIBLING);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
