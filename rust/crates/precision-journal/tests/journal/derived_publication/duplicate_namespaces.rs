//! Two namespaces over one input that differ only in their analysis request are two publications.

use super::support::{publish_native, select_request};
use crate::common::Project;
use crate::common::native_publication::native_fixture_with_minimum_characters;
use crate::common::status_evidence;
use precision_journal::NamespaceState;
use precision_resource_bounds::ResourceBounds;
use precision_store::{Store, StoreRead, TableName};
use precision_store_redb::RedbStore;

#[test]
fn namespaces_differing_only_in_their_request_are_held_and_counted_apart() {
    let project = Project::new();
    let first_fixture = native_fixture_with_minimum_characters(&[0xc3], 4);
    let second_fixture = native_fixture_with_minimum_characters(&[0xc3], 8);
    let first = first_fixture.recipe.namespace().unwrap();
    let second = second_fixture.recipe.namespace().unwrap();
    assert_ne!(first, second);
    for recipe in [&first_fixture.recipe, &second_fixture.recipe] {
        project
            .journal
            .append(&select_request(recipe))
            .unwrap()
            .continue_value()
            .expect("selection must complete");
    }
    for fixture in [first_fixture, second_fixture] {
        let capability = project
            .journal
            .register_native_producer(fixture.recipe.clone())
            .unwrap();
        let snapshot = project
            .journal
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("snapshot must complete");
        publish_native(&project, &capability, &snapshot, fixture).unwrap();
    }
    let check = |journal: &precision_journal::Journal<_>| {
        let evidence = status_evidence(journal);
        let namespaces = &evidence.namespaces;
        assert_eq!(namespaces.len(), 2);
        for namespace in [first, second] {
            assert_eq!(namespaces[&namespace].state, NamespaceState::Current);
        }
    };
    check(&project.journal);
    let reopened = project.reopened();
    check(&reopened.journal);
}

/// The stored catalogue total: the bytes the root row records.
fn stored_catalogue_total(store: &RedbStore) -> u64 {
    let root = store
        .read()
        .unwrap()
        .scan_from(
            TableName::new("derived-catalog-g1").unwrap(),
            &[],
            usize::MAX,
        )
        .unwrap()
        .remove(0);
    let text = String::from_utf8(root.value().to_vec()).unwrap();
    let field = "\"cumulative_bytes\":";
    text.split(field)
        .nth(1)
        .unwrap()
        .split(|character: char| !character.is_ascii_digit())
        .next()
        .unwrap()
        .parse()
        .unwrap()
}

#[test]
fn two_namespaces_over_one_input_count_apart_against_derived_cache_size() {
    let project = Project::new();
    let first_fixture = native_fixture_with_minimum_characters(&[0xc3], 4);
    let second_fixture = native_fixture_with_minimum_characters(&[0xc3], 8);
    for recipe in [&first_fixture.recipe, &second_fixture.recipe] {
        project
            .journal
            .append(&select_request(recipe))
            .unwrap()
            .continue_value()
            .expect("selection must complete");
    }
    let first_recipe = first_fixture.recipe.clone();
    let second_recipe = second_fixture.recipe.clone();
    let capability = project
        .journal
        .register_native_producer(first_recipe.clone())
        .unwrap();
    let snapshot = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    publish_native(&project, &capability, &snapshot, first_fixture).unwrap();
    let (project, after_first) = project.read_closed(stored_catalogue_total);
    let capability = project
        .journal
        .register_native_producer(second_recipe.clone())
        .unwrap();
    let snapshot = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    publish_native(&project, &capability, &snapshot, second_fixture).unwrap();
    let (project, after_second) = project.read_closed(stored_catalogue_total);
    assert!(after_second > after_first);
    let fitting = project.reopened_with_bounds(
        ResourceBounds::builder()
            .derived_cache_size_bytes(after_second)
            .build(),
    );
    assert_eq!(status_evidence(&fitting.journal).namespaces.len(), 2);
    let Project { directory, journal } = fitting;
    drop(journal);
    let lowered = crate::common::open_journal(
        precision_store_redb::RedbStore::open(&Project::store_path(&directory)).unwrap(),
        directory.path(),
        ResourceBounds::builder()
            .derived_cache_size_bytes(after_first)
            .build(),
    )
    .expect("a byte limit below what the catalogue holds never refuses the open")
    .continue_value()
    .expect("journal open must complete");
    assert_eq!(status_evidence(&lowered).namespaces.len(), 2);
}
