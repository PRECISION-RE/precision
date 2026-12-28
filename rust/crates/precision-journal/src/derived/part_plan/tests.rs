use precision_attribution::{ClientName, MinimalAttribution, TrackedAttribution};
use precision_binary_model::InputIdentity;
use precision_claims::{SelectedAnalysis, SelectedAnalysisSet};
use precision_project_format::ProjectManifest;

use super::*;
use crate::derived::retention_measure::RetentionMeasure;

#[test]
fn canonical_plans_need_only_fixed_retention_and_observed_eligibility() {
    let namespace = NamespaceId::new(InputIdentity::of_content(b"fixed planning namespace"));
    let manifest = ProjectManifest::builder().build();
    let bounds = ResourceBounds::default();
    for current in [false, true] {
        let facts = NamespacePlanningFacts {
            retention: RetentionMeasure::of_parts(3, 1, 4096),
            current,
        };
        assert_eq!(
            canonical_parts(&manifest, None, &bounds)(namespace, &facts),
            PartPlan {
                claims: false,
                reads: current,
                qualification: false
            }
        );
        assert_eq!(
            canonical_parts(&manifest, Some(namespace), &bounds)(namespace, &facts),
            PartPlan::ALL
        );
        assert_eq!(header_only_parts()(namespace, &facts), PartPlan::NONE);
    }
}

#[test]
fn selected_and_confirmed_parts_preserve_their_original_item_requirements() {
    let header = crate::derived::tests::support::stored_header();
    let namespace = header.recipe.namespace().unwrap();
    let selection = SelectedAnalysis::builder()
        .namespace(namespace)
        .request(header.recipe.request)
        .selected_by(TrackedAttribution::Minimal(MinimalAttribution::new(
            ClientName::new("planning-facts-test").unwrap(),
        )))
        .build();
    let manifest = ProjectManifest::builder()
        .selected_analysis(SelectedAnalysisSet::new(vec![selection]).unwrap())
        .build();
    let bounds = ResourceBounds::default();
    let facts = NamespacePlanningFacts {
        retention: RetentionMeasure::of_parts(3, 1, 4096),
        current: false,
    };
    assert_eq!(
        canonical_parts(&manifest, None, &bounds)(namespace, &facts),
        PartPlan {
            claims: true,
            reads: true,
            qualification: false
        }
    );
    assert_eq!(
        confirmed_parts(&manifest, &[namespace], &bounds)(namespace, &facts),
        PartPlan::ALL
    );
}

#[test]
fn either_retention_dimension_holds_even_explicit_or_confirmation_targets() {
    let namespace = NamespaceId::new(InputIdentity::of_content(b"held planning namespace"));
    let manifest = ProjectManifest::builder().build();
    let facts = NamespacePlanningFacts {
        retention: RetentionMeasure::of_parts(3, 1, 4096),
        current: true,
    };
    for bounds in [
        ResourceBounds::builder().entry_count(3).build(),
        ResourceBounds::builder().pass_memory_bytes(4095).build(),
    ] {
        assert_eq!(
            canonical_parts(&manifest, Some(namespace), &bounds)(namespace, &facts),
            PartPlan::NONE
        );
        assert_eq!(
            confirmed_parts(&manifest, &[namespace], &bounds)(namespace, &facts),
            PartPlan::NONE
        );
    }
    let exact = ResourceBounds::builder()
        .entry_count(4)
        .pass_memory_bytes(4096)
        .build();
    assert_eq!(
        canonical_parts(&manifest, Some(namespace), &exact)(namespace, &facts),
        PartPlan::ALL
    );
}

#[test]
fn actual_catalogue_readers_and_writers_deliver_fixed_facts_to_the_plan() {
    use precision_store::Store;

    let (_directory, store, _, header) =
        crate::derived::tests::support::pending_header_catalogue(0);
    let reader = store.read().unwrap();
    assert_catalogue_planning_facts(&reader, &header);
    drop(reader);
    let writer = store.write().unwrap();
    assert_catalogue_planning_facts(&writer, &header);
}

fn assert_catalogue_planning_facts(
    reader: &impl precision_store::StoreRead,
    header: &crate::derived::storage::NamespaceHeader,
) {
    let namespace = header.recipe.namespace().unwrap();
    let calls = std::cell::Cell::new(0);
    let plan = |actual, facts: &NamespacePlanningFacts| {
        assert_eq!(actual, namespace);
        assert_eq!(
            facts.retention.entries,
            header.counts.claims + header.counts.reads
        );
        assert_eq!(facts.retention.memory, header.memory);
        assert_eq!(
            facts.current,
            header.state == crate::NamespaceState::Current
        );
        calls.set(calls.get() + 1);
        PartPlan::NONE
    };
    let bounds = ResourceBounds::default();
    let std::ops::ControlFlow::Continue(read) = crate::derived::storage::read_catalog_view(
        reader,
        &plan,
        &precision_claims::SelectedAnalysisSet::default(),
        &bounds,
    )
    .unwrap() else {
        panic!("catalogue view stopped");
    };
    let catalog = read.catalog;
    assert_eq!(calls.get(), 1);
    assert!(catalog.namespaces.contains_key(&namespace));
}
