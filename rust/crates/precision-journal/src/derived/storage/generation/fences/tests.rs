use precision_project_format::encode_record;
use precision_store::{Store, StoreWriter};

use super::{Fences, write_fence};
use crate::NamespaceState;
use crate::derived::storage::editions::identity::EditionIdentity;
use crate::derived::storage::editions::location::EditionLocation;
use crate::derived::storage::editions::tests::item_fixture::item_fixture;
use crate::derived::storage::editions::tests::raw_tables::snapshot;

#[test]
fn a_fence_counts_all_edition_metadata_and_both_indexes_without_rewriting_original_rows() {
    let fixture = item_fixture();
    let other = EditionLocation {
        namespace: fixture.source.namespace,
        edition: EditionIdentity::new(precision_binary_model::InputIdentity::of_content(
            b"damaged historical production",
        )),
    };
    let mut writer = fixture.store.write().unwrap();
    writer
        .put(
            fixture.tables.namespaces().unwrap(),
            &other.key(),
            &encode_record(&NamespaceState::Current).unwrap(),
        )
        .unwrap();
    writer.commit().unwrap();
    let before = snapshot(&fixture.store.read().unwrap());
    let header_bytes: u64 = before[fixture.tables.namespaces().unwrap().as_str()]
        .iter()
        .map(|row| (row.key().len() + row.value().len()) as u64)
        .sum();
    let mut writer = fixture.store.write().unwrap();
    assert!(
        write_fence(
            &mut writer,
            &fixture.tables,
            fixture.source.namespace,
            &mut || Ok(std::ops::ControlFlow::Continue(())),
        )
        .unwrap()
        .is_continue()
    );
    writer.commit().unwrap();
    let reader = fixture.store.read().unwrap();
    let fences = Fences::read(&reader).unwrap();
    let counted = fences.rows_of(fixture.tables.generation()).unwrap();
    assert_eq!(counted.header_bytes, header_bytes);
    assert_eq!(counted.items, fixture.counts.total());
    assert_eq!(counted.owners, fixture.counts.claims);
    assert_eq!(counted.elements, fixture.counts.claims);
    let after = snapshot(&reader);
    for (name, rows) in before {
        assert_eq!(after[&name], rows);
    }
}
