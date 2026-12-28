//! A retained row must fit before a lazy read takes ownership of it.

use precision_claims::{Claim, CrossReferenceKind, Element};
use precision_journal::{ArbitrationSnapshot, DerivedError, JournalError};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use precision_store::Store;

use super::counting_store::{
    CLAIM_KIND_TAG, CopiedRows, CountingStore, ReadKeys, item_kind_tags_copied, item_kind_tags_read,
};
use super::support::{
    call_then_memory_code, closed, fixture_with_oversized_claims, publish_fixture,
    publish_unselected, with_oversized_claims,
};
use crate::common::Project;
use crate::common::native_publication::{NativeFixture, native_fixture_with_minimum_characters};

fn snapshot_under(
    directory: &tempfile::TempDir,
    bounds: ResourceBounds,
) -> (ArbitrationSnapshot, ReadKeys, CopiedRows) {
    let store = CountingStore::open(&Project::store_path(directory)).unwrap();
    let read = store.read_keys.clone();
    let copied = store.copied_rows.clone();
    let journal = crate::common::open_journal(store, directory.path(), bounds)
        .unwrap()
        .continue_value()
        .expect("open completed");
    let snapshot = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    read.lock().unwrap().clear();
    copied.lock().unwrap().clear();
    (snapshot, read, copied)
}

fn assert_bound(error: &JournalError, expected: ResourceBound, ceiling: u64, measure: u64) {
    assert!(
        matches!(
            error,
            JournalError::Derived(DerivedError::Bound(ResourceBoundError::LimitReached {
                bound, limit, attempted
            })) if *bound == expected && *limit == ceiling && *attempted == measure
        ),
        "{error:?}"
    );
}

#[test]
fn an_element_lookup_refuses_a_large_claim_without_copying_it() {
    let project = Project::new();
    let fixture = fixture_with_oversized_claims(&call_then_memory_code());
    let first = fixture
        .claims
        .iter()
        .min_by_key(|claim| claim.id())
        .unwrap();
    let element = first.content().element();
    let length = precision_project_format::encode_record(first)
        .unwrap()
        .len() as u64;
    let (namespace, _) = publish_fixture(&project.journal, fixture);
    let directory = closed(project);
    let limit = length - 1;
    let (snapshot, read, copied) = snapshot_under(
        &directory,
        ResourceBounds::builder().pass_memory_bytes(limit).build(),
    );
    let error = snapshot.claims_of_element(&element).unwrap_err();
    let identity = namespace.identity();
    assert_eq!(
        item_kind_tags_read(&read, identity.digest()),
        [CLAIM_KIND_TAG]
    );
    assert_eq!(
        item_kind_tags_copied(&copied, identity.digest()),
        Vec::<u8>::new()
    );
    assert_bound(&error, ResourceBound::PassMemory, limit, length);

    read.lock().unwrap().clear();
    let hold = snapshot
        .retention_hold(namespace)
        .expect("the namespace exceeds the limit");
    assert_bound(
        &snapshot.namespace_reads(namespace).unwrap_err(),
        ResourceBound::PassMemory,
        limit,
        hold.measure,
    );
    assert_eq!(
        item_kind_tags_read(&read, identity.digest()),
        Vec::<u8>::new()
    );
}

#[test]
fn a_held_namespace_refuses_lazy_claims_and_reads_before_visiting_any_item() {
    let project = Project::new();
    let (namespace, count) = publish_unselected(&project.journal, &call_then_memory_code());
    assert!(count > 0);
    let directory = closed(project);
    let limit = count as u64;
    let (snapshot, read, _) = snapshot_under(
        &directory,
        ResourceBounds::builder().entry_count(limit).build(),
    );
    let hold = snapshot
        .retention_hold(namespace)
        .expect("reads add to the claim count");
    assert_eq!(hold.limit.bound(), ResourceBound::EntryCount);
    assert!(hold.measure > limit);
    let claims = snapshot.retained_claims();
    let reads = snapshot.namespace_reads(namespace);
    assert_eq!(
        item_kind_tags_read(&read, namespace.identity().digest()),
        Vec::<u8>::new()
    );
    assert_bound(
        &claims.unwrap_err(),
        ResourceBound::EntryCount,
        limit,
        hold.measure,
    );
    assert_bound(
        &reads.unwrap_err(),
        ResourceBound::EntryCount,
        limit,
        hold.measure,
    );
}

#[test]
fn one_element_shares_a_byte_budget_across_two_held_families() {
    check_shared_budget(ResourceBound::PassMemory, with_oversized_claims, |claims| {
        claims
            .iter()
            .map(|claim| {
                precision_project_format::encode_record(claim)
                    .unwrap()
                    .len() as u64
            })
            .sum()
    });
}

#[test]
fn one_element_shares_an_entry_budget_across_two_held_families() {
    // Large dependency sets exhaust the entry budget during open, before the indexed query.
    check_shared_budget(
        ResourceBound::EntryCount,
        std::convert::identity,
        |claims| claims.len() as u64,
    );
}

fn check_shared_budget(
    bound: ResourceBound,
    prepare: impl Fn(NativeFixture) -> NativeFixture,
    measure: impl Fn(&[Claim]) -> u64,
) {
    let project = Project::new();
    let code = call_then_memory_code();
    let [first, second] =
        [4, 8].map(|minimum| prepare(native_fixture_with_minimum_characters(&code, minimum)));
    // The memory reference contributes one claim per family. The call contributes two other claims.
    let reference = first
        .qualification
        .references()
        .iter()
        .find(|reference| reference.kind() == CrossReferenceKind::Data)
        .unwrap();
    let element = Element::new(first.recipe.request.input, reference.source());
    let (left, _) = publish_fixture(&project.journal, first);
    let revision = project
        .journal
        .analysis_summary()
        .unwrap()
        .continue_value()
        .unwrap()
        .revision;
    project
        .journal
        .advance_family_generation(revision, &[])
        .unwrap()
        .continue_value()
        .expect("advance completed");
    let (right, _) = publish_fixture(&project.journal, second);
    assert_ne!(left, right);
    let expected: Vec<_> = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .unwrap()
        .retained_claims()
        .unwrap()
        .continue_value()
        .unwrap()
        .into_iter()
        .filter(|claim| claim.content().element() == element)
        .collect();
    assert_eq!(expected.len(), 2);
    let total = measure(&expected);
    let directory = closed(project);
    for limit in [total, total - 1] {
        let mut bounds = ResourceBounds::default();
        bounds.set_limit(bound, limit);
        let (snapshot, read, copied) = snapshot_under(&directory, bounds);
        for namespace in [left, right] {
            let hold = snapshot.retention_hold(namespace).unwrap();
            assert_eq!(hold.limit.bound(), bound);
        }
        let result = snapshot.claims_of_element(&element);
        for namespace in [left, right] {
            assert_eq!(
                item_kind_tags_copied(&copied, namespace.identity().digest()),
                Vec::<u8>::new()
            );
        }
        if limit == total {
            assert_eq!(result.unwrap().continue_value().unwrap(), expected);
        } else {
            assert_bound(&result.unwrap_err(), bound, limit, total);
            if bound == ResourceBound::EntryCount {
                let visited = read
                    .lock()
                    .unwrap()
                    .iter()
                    .filter(|(table, _)| table.starts_with("derived-items-g"))
                    .count();
                assert_eq!(visited as u64, limit);
            }
        }
    }
}
