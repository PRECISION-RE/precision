use super::*;
use precision_resource_bounds::{ResourceBound, ResourceBounds};
use precision_store::{Store, StoreWriter};

const WORKSPACE_BYTES: u64 = 16 * 1024;
const SIBLING_BYTES: u64 = 32;

fn point<'memory, 'resources>(
    reader: &impl StoreRead,
    namespace: NamespaceId,
    memory: &'memory ScopedMemory<'resources, ResourceBounds>,
) -> Result<Option<ResolvedProductionFacts<'memory, 'resources, ResourceBounds>>, JournalError> {
    let tables = crate::derived::storage::tables_of(reader, namespace)?;
    let ControlFlow::Continue(facts) = read_production_facts(
        reader,
        &tables,
        namespace,
        NamespaceSource::Observed,
        memory,
    )?
    else {
        panic!("unexpected stop")
    };
    Ok(facts)
}

#[test]
fn immutable_point_facts_leave_large_recipe_metadata_borrowed_and_keep_the_original_result_grant() {
    let (_directory, store, _, header) =
        crate::derived::tests::support::pending_header_catalogue(1_000);
    let namespace = header.recipe.namespace().unwrap();
    let digest = header.content_digest;
    assert!(
        precision_project_format::encode_record(&header)
            .unwrap()
            .len() as u64
            > WORKSPACE_BYTES
    );
    drop(header);
    assert_point(&store.read().unwrap(), namespace, digest, false);
    assert_point(&store.write().unwrap(), namespace, digest, true);
}

fn assert_point(
    reader: &impl StoreRead,
    namespace: NamespaceId,
    digest: InputIdentity,
    writing: bool,
) {
    let bounds = ResourceBounds::builder()
        .pass_memory_bytes(WORKSPACE_BYTES)
        .build();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(SIBLING_BYTES).unwrap();
    let allocations = allocation_counter::measure(|| {
        let source = point(reader, namespace, &memory).unwrap().unwrap();
        assert_eq!(source.measures.content_digest(), digest);
        assert!(memory.retained_bytes() > SIBLING_BYTES);
        assert!(
            reader
                .get(
                    crate::constants::STATE_TABLE,
                    crate::schema::LAYOUT_SELECTOR_KEY
                )
                .unwrap()
                .is_some()
        );
        drop(source);
        assert_eq!(memory.retained_bytes(), SIBLING_BYTES);
    });
    eprintln!(
        "writer={writing} immutable_point_allocation_peak_bytes={}",
        allocations.bytes_max
    );
    assert!(
        allocations.bytes_max <= bounds.limit(ResourceBound::PassMemory),
        "{allocations:?}"
    );
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn a_missing_immutable_point_route_never_copies_the_orphaned_producing_recipe() {
    let (_directory, store, _, header) =
        crate::derived::tests::support::pending_header_catalogue(1_000);
    let namespace = header.recipe.namespace().unwrap();
    drop(header);
    let mut writer = store.write().unwrap();
    writer
        .delete(
            crate::constants::STATE_TABLE,
            &crate::schema::NamespaceRoute::key(namespace.identity().digest()),
        )
        .unwrap();
    writer.commit().unwrap();
    assert_missing(&store.read().unwrap(), namespace, false);
    assert_missing(&store.write().unwrap(), namespace, true);
}

fn assert_missing(reader: &impl StoreRead, namespace: NamespaceId, writing: bool) {
    let bounds = ResourceBounds::builder()
        .pass_memory_bytes(WORKSPACE_BYTES)
        .build();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(SIBLING_BYTES).unwrap();
    let allocations = allocation_counter::measure(|| {
        assert!(matches!(
            point(reader, namespace, &memory),
            Err(JournalError::NamespaceRouteMissing)
        ));
        assert_eq!(memory.retained_bytes(), SIBLING_BYTES);
        assert!(
            reader
                .get(
                    crate::constants::STATE_TABLE,
                    crate::schema::LAYOUT_SELECTOR_KEY
                )
                .unwrap()
                .is_some()
        );
    });
    eprintln!(
        "writer={writing} orphaned_immutable_point_allocation_peak_bytes={}",
        allocations.bytes_max
    );
    assert!(
        allocations.bytes_max <= bounds.limit(ResourceBound::PassMemory),
        "{allocations:?}"
    );
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}
