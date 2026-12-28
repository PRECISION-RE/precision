use precision_project_format::encode_record;
use precision_resource_bounds::{ResourceBound, ResourceBounds, ScopedMemory};

fn assert_borrowed_verification(
    reader: &impl precision_store::StoreRead,
    expected: &super::CatalogRoot,
    writing: bool,
) {
    let bounds = ResourceBounds::builder()
        .pass_memory_bytes(16 * 1024)
        .build();
    let allocations = allocation_counter::measure(|| {
        let memory = ScopedMemory::new(&bounds);
        let std::ops::ControlFlow::Continue(root) =
            super::super::catalog_validation::verify_catalogue(
                reader,
                &memory,
                &|| Ok(()),
                &mut false,
                |root| root,
                |namespace, scopes, _grant| {
                    panic!("unexpected scopes for {namespace:?}: {scopes:?}")
                },
            )
            .unwrap()
        else {
            panic!("unexpected stop")
        };
        assert_eq!(root.root(), expected);
    });
    assert!(
        allocations.bytes_max <= bounds.limit(ResourceBound::PassMemory),
        "{allocations:?}"
    );
    eprintln!(
        "writer={writing} verifier_allocation_peak_bytes={}",
        allocations.bytes_max
    );
}

#[test]
fn pending_header_integrity_borrows_large_recipe_bytes_on_readers_and_writers() {
    use precision_store::Store;
    let (_directory, store, root, header) =
        crate::derived::tests::support::pending_header_catalogue(10_000);
    assert!(encode_record(&header).unwrap().len() > 16 * 1024);
    drop(header);
    let reader = store.read().unwrap();
    assert_borrowed_verification(&reader, &root, false);
    drop(reader);
    let writer = store.write().unwrap();
    assert_borrowed_verification(&writer, &root, true);
}
