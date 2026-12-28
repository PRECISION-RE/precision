//! Native claims carry the analysis-semantics version, never the product version.

use super::super::support::{descriptor, open, parts_with_native_artifact};
use super::review_provenance::{exclude_native_reference, seeded_qualified_conflict};
use super::support::{MINIMUM_STRING_CHARACTERS, select_native_fixture, selected_native};
use crate::support::Workspace;
use precision_claims::{
    Claim, ClaimContent, ClaimId, ConflictId, Policy, Producer, ProducerVersion, resolve,
};
use precision_fixtures::CountingIcedDecoder;
use precision_journal::CacheIdentity;
use precision_operations::ANALYSIS_SEMANTICS_VERSION;
use precision_reproducibility::{ProviderReproducibility, ProviderVersion};
use precision_resource_bounds::ResourceBounds;
use std::sync::{Arc, atomic::AtomicUsize};

#[test]
fn native_claims_carry_the_analysis_semantics_version() {
    let workspace = Workspace::new();
    let (operations, _input, namespace) = selected_native(&workspace);
    let scope = crate::support::complete_status(&operations)
        .unwrap()
        .catalog
        .namespaces[&namespace]
        .clone();
    assert_ne!(scope.claims().unwrap_or_default(), []);
    for claim in scope.claims().unwrap_or_default() {
        assert_eq!(
            claim.content().producer().version().as_str(),
            ANALYSIS_SEMANTICS_VERSION
        );
    }
}

fn published_conflict(
    decoder_version: &str,
    artifact: &str,
) -> (ClaimId, ConflictId, CacheIdentity) {
    let workspace = Workspace::new();
    let mut provider = descriptor("qualified-decoder");
    provider.version = ProviderVersion::new(decoder_version).unwrap();
    provider.declared_semantics = Some(ProviderVersion::new(ANALYSIS_SEMANTICS_VERSION).unwrap());
    let decoder = CountingIcedDecoder::builder()
        .calls(Arc::new(AtomicUsize::new(0)))
        .reproducibility(ProviderReproducibility::Attested(provider))
        .build();
    let operations = open(
        &workspace,
        parts_with_native_artifact(Arc::new(decoder), artifact),
        ResourceBounds::default(),
    );
    let (input, namespace) = select_native_fixture(&workspace, &operations);
    let recipe = operations
        .native_recipe(input, &[], MINIMUM_STRING_CHARACTERS)
        .unwrap()
        .continue_value()
        .expect("recipe admitted");
    assert_eq!(recipe.namespace().unwrap(), namespace);
    assert_eq!(
        recipe.request.producer.version().as_str(),
        ANALYSIS_SEMANTICS_VERSION
    );
    let (claim, conflict) = exclude_native_reference(&operations, namespace);
    (claim.id(), conflict.id(), recipe.identity)
}

#[test]
fn the_same_native_claim_and_conflict_survive_provider_and_artifact_changes() {
    let (claim, conflict, cache) = published_conflict("1.0", "package-a");
    for (next_claim, next_conflict, next_cache) in [
        published_conflict("2.0", "package-a"),
        published_conflict("1.0", "package-b"),
    ] {
        assert_eq!(next_claim, claim);
        assert_eq!(next_conflict, conflict);
        assert_ne!(next_cache, cache);
    }
}

#[test]
fn changing_only_the_native_semantics_changes_the_claim_and_its_dispute() {
    let workspace = Workspace::new();
    let (_operations, _, original, details) = seeded_qualified_conflict(&workspace);
    let claims = details.current().unwrap().evidence().claims();
    let content = original.content();
    let input = content.element().input().unwrap();
    let identify = |version: ProducerVersion| {
        let producer = Producer::builder()
            .name(content.producer().name().clone())
            .version(version)
            .build();
        let changed = Claim::new(
            ClaimContent::builder()
                .bounds(&ResourceBounds::default())
                .element(content.element())
                .value(content.value().clone())
                .source(content.source())
                .producer(producer)
                .attribution(content.attribution().clone())
                .evidence(content.evidence())
                .build()
                .unwrap(),
        );
        let id = changed.id();
        let mut participants = claims.to_vec();
        let selected = participants
            .iter_mut()
            .find(|entry| entry.id() == original.id())
            .unwrap();
        *selected = changed;
        let result = resolve(&participants, &Policy::default(), &[input]);
        assert_eq!(result.conflicts().len(), 1);
        let conflict = &result.conflicts()[0];
        assert!(conflict.claims().contains(&id));
        (id, conflict.id())
    };
    let before = identify(content.producer().version().clone());
    assert_eq!(before, (original.id(), details.id()));
    let (claim, conflict) = identify(ProducerVersion::new("changed-analysis-semantics").unwrap());
    assert_ne!(claim, before.0);
    assert_ne!(conflict, before.1);
}
