use precision_binary_model::InputIdentity;
use precision_claims::NamespaceId;
use precision_resource_bounds::ResourceBounds;
use precision_store::{Store, StoreWriter};
use precision_store_redb::RedbStore;

use crate::OpeningCheckpoint;
use crate::constants::STATE_TABLE;
use crate::derived::storage::generation::record_baseline_loss;
use crate::derived::storage::{initialize_catalog, read_root};
use crate::derived::{CatalogInitialization, FamilyTables};
use crate::schema::{
    BaselineLossCause, FamilyDescriptor, FamilyGeneration, LAYOUT_SELECTOR_KEY, LayoutSelector,
};

#[test]
fn first_immutable_catalogue_root_counts_preserved_baseline_losses_and_existing_open_keeps_every_byte()
 {
    let directory = tempfile::tempdir().unwrap();
    let store = RedbStore::open(&directory.path().join("initial-loss.redb")).unwrap();
    let tables = FamilyTables::of(FamilyGeneration::FIRST);
    let namespace = NamespaceId::new(InputIdentity::of_content(
        b"discarded-before-initialization",
    ));
    let mut writer = store.write().unwrap();
    writer
        .put(
            STATE_TABLE,
            LAYOUT_SELECTOR_KEY,
            &LayoutSelector::first().encode(),
        )
        .unwrap();
    writer
        .put(
            STATE_TABLE,
            &FamilyDescriptor::key(tables.generation()),
            &FamilyDescriptor::active(tables.generation()).encode(),
        )
        .unwrap();
    let losses =
        record_baseline_loss(&mut writer, namespace, BaselineLossCause::StoreLayoutLift).unwrap();
    assert!(losses > 0);
    let bounds = ResourceBounds::default();
    let checkpoint = OpeningCheckpoint::infallible();
    assert!(matches!(
        initialize_catalog(
            &mut writer,
            &precision_resource_bounds::ScopedMemory::new(&bounds),
            &checkpoint
        )
        .unwrap(),
        std::ops::ControlFlow::Continue(CatalogInitialization::Initialized)
    ));
    let std::ops::ControlFlow::Continue(root) = read_root(&writer, &bounds).unwrap() else {
        panic!("catalogue root read stopped");
    };
    assert_eq!(root.namespace_count, 0);
    assert_eq!(root.cumulative_bytes, losses);
    let original = precision_fixtures::read_table_rows(&writer);
    assert!(matches!(
        initialize_catalog(
            &mut writer,
            &precision_resource_bounds::ScopedMemory::new(&bounds),
            &checkpoint
        )
        .unwrap(),
        std::ops::ControlFlow::Continue(CatalogInitialization::Existing)
    ));
    assert_eq!(precision_fixtures::read_table_rows(&writer), original);
    writer.commit().unwrap();
    assert_eq!(
        read_root(&store.read().unwrap(), &bounds).unwrap(),
        std::ops::ControlFlow::Continue(root)
    );
}
