use precision_project_format::encode_record;
use precision_resource_bounds::ResourceBounds;
use precision_store::{Store, StoreRead, StoreWriter};

use super::*;
use crate::derived::storage::editions::tests::index_fixture::claim_item_key;
use crate::derived::storage::editions::tests::item_fixture::{item_fixture, large_comment_claim};

const WORKSPACE_BYTES: u64 = 4 * 1024;
const SIBLING_BYTES: u64 = 32;

#[test]
fn source_traversal_borrows_a_large_original_row_and_stops_on_the_first_visitor_failure() {
    let fixture = item_fixture();
    let claim = large_comment_claim();
    let bytes = encode_record(&claim).unwrap();
    assert!(bytes.len() as u64 > WORKSPACE_BYTES);
    let key = claim_item_key(fixture.source, claim.id());
    let mut writer = fixture.store.write().unwrap();
    let replacing = writer
        .get(fixture.tables.items().unwrap(), &key)
        .unwrap()
        .is_some();
    writer
        .put(fixture.tables.items().unwrap(), &key, &bytes)
        .unwrap();
    writer.commit().unwrap();
    for writing in [false, true] {
        let reader: Box<dyn StoreRead> = if writing {
            Box::new(fixture.store.write().unwrap())
        } else {
            Box::new(fixture.store.read().unwrap())
        };
        let bounds = ResourceBounds::builder()
            .pass_memory_bytes(WORKSPACE_BYTES)
            .build();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(SIBLING_BYTES).unwrap();
        let mut rows = 0;
        let mut large_seen = 0;
        let allocations = allocation_counter::measure(|| {
            let outcome = visit_source_rows(
                &*reader,
                fixture.tables.items().unwrap(),
                EditionSourceKey::Location(&fixture.source),
                &memory,
                |actual_key, original| {
                    rows += 1;
                    if actual_key == key {
                        assert_eq!(original, bytes);
                        large_seen += 1;
                    }
                    assert!(memory.retained_bytes() > SIBLING_BYTES);
                    Ok(ControlFlow::Continue(()))
                },
            )
            .unwrap();
            assert_eq!(outcome, ControlFlow::Continue(()));
        });
        assert_eq!(rows, fixture.counts.total() + u64::from(!replacing));
        assert_eq!(large_seen, 1);
        assert!(allocations.bytes_max <= WORKSPACE_BYTES, "{allocations:?}");
        assert_eq!(memory.retained_bytes(), SIBLING_BYTES);
        let mut visited = 0;
        let failure = visit_source_rows(
            &*reader,
            fixture.tables.items().unwrap(),
            EditionSourceKey::Location(&fixture.source),
            &memory,
            |_, _| {
                visited += 1;
                Err(JournalError::SequenceExhausted)
            },
        )
        .unwrap_err();
        assert!(matches!(failure, JournalError::SequenceExhausted));
        assert_eq!(visited, 1);
        assert_eq!(memory.retained_bytes(), SIBLING_BYTES);
        let mut stopped_rows = 0;
        let outcome = visit_source_rows(
            &*reader,
            fixture.tables.items().unwrap(),
            EditionSourceKey::Location(&fixture.source),
            &memory,
            |_, _| {
                stopped_rows += 1;
                Ok(ControlFlow::Break(()))
            },
        )
        .unwrap();
        assert_eq!(outcome, ControlFlow::Break(()));
        assert_eq!(stopped_rows, 1);
        assert_eq!(memory.retained_bytes(), SIBLING_BYTES);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
