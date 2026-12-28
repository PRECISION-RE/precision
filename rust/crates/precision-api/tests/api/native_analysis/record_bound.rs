use super::support::{check_status, client, loaded, loaded_with_config, status};
use crate::support::{Harness, human};
use precision_contract::precision::analysis::v1 as wire;
use precision_fixtures::{SMALL_IMAGE_TEXT_ADDRESS, largest_identity_encoding};
use precision_operations::OperationsConfig;
use precision_resource_bounds::ResourceBounds;

const SELECTION_ENTRY_COUNT: usize = 256;

/// Largest record unit of the status: a claim, a read, a qualification reference or an attestation.
fn largest_record_unit(status: &crate::support::Status) -> usize {
    let claims = status
        .catalog
        .namespaces
        .values()
        .flat_map(|namespace| namespace.claims().unwrap());
    let reads = status
        .catalog
        .namespaces
        .values()
        .flat_map(|namespace| namespace.reads().unwrap().observations());
    let references = status
        .catalog
        .namespaces
        .values()
        .filter_map(|namespace| namespace.qualification())
        .flat_map(precision_static_analysis::NativeQualification::references);
    largest_identity_encoding(claims)
        .max(largest_identity_encoding(reads))
        .max(largest_identity_encoding(references))
        .max(largest_identity_encoding(&status.attestations))
}

/// Largest namespace recipe: the producer checks it against the record bound when it publishes.
fn largest_recipe(status: &crate::support::Status) -> usize {
    largest_identity_encoding(
        status
            .catalog
            .namespaces
            .values()
            .map(precision_journal::CatalogNamespace::recipe),
    )
}

fn bounded_by_record(record_size: usize) -> OperationsConfig {
    OperationsConfig::builder()
        .bounds(
            ResourceBounds::builder()
                .project_record_size_bytes(u64::try_from(record_size).unwrap())
                .build(),
        )
        .build()
}

async fn publish(harness: &Harness, parameters: &wire::NativeAnalysisParameters) {
    let who = human("native-batch", "alice");
    let before = status(harness).await;
    client(harness, &who)
        .select_native_analysis(wire::SelectNativeAnalysisRequest {
            parameters: parameters.clone().into(),
            expected_revision: before.revision.clone(),
            ..Default::default()
        })
        .await
        .unwrap();
    client(harness, &who)
        .recompute_selected_analysis_with_response_budget(
            wire::RecomputeSelectedAnalysisRequest::default(),
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn status_projects_a_catalogue_larger_than_one_record_under_the_configuration_that_published_it()
 {
    let (measured, parameters) = loaded();
    publish(&measured, &parameters).await;
    let measured_status = crate::support::status_of(measured.api.operations());
    let record_size = largest_record_unit(&measured_status);
    // The API admission measures the serialized catalog, so the precondition holds in that encoding too.
    let catalogue_json = serde_json::to_vec(&measured_status.catalog).unwrap().len();
    let catalogue_identity = precision_project_format::encode_identity(&measured_status.catalog)
        .unwrap()
        .len();
    assert!(
        catalogue_json > record_size && catalogue_identity > record_size,
        "the catalogue must exceed one record in both encodings for the test to exercise its aggregate"
    );

    // The producer also checks each namespace recipe, so the bound admits the largest of both.
    let bound = record_size.max(largest_recipe(&measured_status));
    let (bounded, parameters) = loaded_with_config(bounded_by_record(bound));
    publish(&bounded, &parameters).await;
    let bounded_status = crate::support::status_of(bounded.api.operations());
    let projected = status(&bounded).await;
    check_status(&bounded_status, &projected);

    let published = measured_status.catalog.namespaces.values().next().unwrap();
    assert_eq!(projected.namespaces.len(), 1);
    let Some(wire::native_namespace_summary::Availability::Available(production)) =
        &projected.namespaces[0].availability
    else {
        panic!("produced source unavailable")
    };
    assert_eq!(
        usize::try_from(production.claim_rows).unwrap(),
        published.claims().unwrap().len()
    );
}

#[tokio::test]
async fn status_projects_a_selection_larger_than_one_record_under_the_configuration_that_selected_it()
 {
    let entries = vec![SMALL_IMAGE_TEXT_ADDRESS; SELECTION_ENTRY_COUNT];
    let (measured, mut parameters) = loaded();
    parameters.entry_points = entries.clone();
    publish(&measured, &parameters).await;
    let measured_status = crate::support::status_of(measured.api.operations());
    let record_size = largest_record_unit(&measured_status);
    // The API admission measures each serialized selection, so the precondition holds in that encoding.
    let selection_json = measured_status
        .selected
        .iter()
        .map(|selection| serde_json::to_vec(selection).unwrap().len())
        .max()
        .unwrap();
    assert!(
        selection_json > record_size,
        "the selection must exceed one record for the test to exercise it"
    );

    let (bounded, mut parameters) = loaded_with_config(bounded_by_record(record_size));
    parameters.entry_points = entries;
    publish(&bounded, &parameters).await;
    let bounded_status = crate::support::status_of(bounded.api.operations());
    let projected = status(&bounded).await;
    check_status(&bounded_status, &projected);
    assert_eq!(projected.selected.len(), 1);
}

#[tokio::test]
async fn a_producing_run_through_the_api_attests_the_project_record_size_it_consumed() {
    let (measured, parameters) = loaded();
    publish(&measured, &parameters).await;
    let measured_status = crate::support::status_of(measured.api.operations());
    let attested = measured_status
        .attestations
        .values()
        .next()
        .expect("the published namespace carries a run attestation");
    assert!(attested.iter().any(|(bound, _limit)| {
        bound == precision_resource_bounds::ResourceBound::ProjectRecordSize
    }));
}
