use super::*;
use crate::derived::storage::editions::tests::item_fixture::item_fixture;
use crate::schema::{DerivedDiscard, LAYOUT_SELECTOR_KEY};
use precision_store::{Store, StoreWriter};

#[test]
fn discarded_immutable_sources_record_one_baseline_loss_and_purge_every_derived_table_without_touching_foreign_rows()
 {
    let fixture = item_fixture();
    fixture.install_catalogue();
    let namespace = fixture.source.namespace;
    let foreign = precision_store::table_name!("foreign-user-evidence");
    let mut writer = fixture.store.write().unwrap();
    writer
        .delete(
            fixture.tables.namespaces().unwrap(),
            namespace.identity().digest(),
        )
        .unwrap();
    let mut other_source = fixture.source.key();
    *other_source.last_mut().unwrap() ^= 1;
    assert_ne!(other_source, fixture.source.key());
    writer
        .put(
            fixture.tables.namespaces().unwrap(),
            &other_source,
            b"unreadable retained production",
        )
        .unwrap();
    writer
        .put(
            fixture.tables.namespaces().unwrap(),
            b"malformed",
            b"original raw evidence",
        )
        .unwrap();
    writer
        .put(foreign, b"private key", b"private value")
        .unwrap();
    writer.commit().unwrap();
    let metadata = fixture
        .store
        .read()
        .unwrap()
        .scan_from(fixture.tables.namespaces().unwrap(), &[], usize::MAX)
        .unwrap();
    let mut writer = fixture.store.write().unwrap();
    let found = record_discarded_baselines(&mut writer).unwrap();
    assert_eq!(found.attributed_headers, 2);
    assert_eq!(found.unattributable_headers, 1);
    assert_eq!(found.namespaces, 1);
    assert!(baseline_is_lost(&writer, namespace).unwrap());
    assert_eq!(
        writer
            .scan_from(fixture.tables.namespaces().unwrap(), &[], usize::MAX)
            .unwrap(),
        metadata
    );
    let loss = writer
        .get(STATE_TABLE, &loss_key(namespace))
        .unwrap()
        .unwrap();
    let repeated = record_discarded_baselines(&mut writer).unwrap();
    assert_eq!(repeated.attributed_headers, 2);
    assert_eq!(repeated.unattributable_headers, 1);
    assert_eq!(repeated.namespaces, 0);
    assert_eq!(
        writer.get(STATE_TABLE, &loss_key(namespace)).unwrap(),
        Some(loss.clone())
    );
    let discarded = DerivedDiscard::purge(&mut writer).unwrap();
    assert_eq!(discarded.catalog, 1);
    assert_eq!(discarded.namespaces, 3);
    assert_eq!(discarded.items as u64, fixture.counts.total());
    assert_eq!(discarded.owners as u64, fixture.counts.claims);
    assert_eq!(discarded.elements as u64, fixture.counts.claims);
    assert_eq!(discarded.attestations, 1);
    assert_eq!(discarded.namespace_routes, 1);
    assert_eq!(
        DerivedDiscard::discard_layout_records(&mut writer).unwrap(),
        2
    );
    writer.commit().unwrap();
    let reader = fixture.store.read().unwrap();
    assert_eq!(crate::schema::family_tables(&reader).unwrap().len(), 0);
    assert_eq!(
        reader.get(STATE_TABLE, &loss_key(namespace)).unwrap(),
        Some(loss)
    );
    assert!(
        reader
            .get(STATE_TABLE, LAYOUT_SELECTOR_KEY)
            .unwrap()
            .is_none()
    );
    assert_eq!(
        reader.get(foreign, b"private key").unwrap(),
        Some(b"private value".to_vec())
    );
}
