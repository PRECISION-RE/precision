//! The namespace of a native recipe is its semantic recipe: a realisation change keeps it, a semantic change moves it.

use super::support::{publish_fixture, select_request};
use crate::common::native_publication::{NativeFixture, native_fixture};
use crate::common::{Project, person};
use precision_claims::{
    Claim, ClaimContent, ClaimId, ConflictId, EvidenceClass, FactValue, Membership, Producer,
    ProducerName, ProducerVersion, ReferenceAssertion, SourceClass,
};
use precision_journal::CacheIdentity;
use precision_reproducibility::{ArtifactIdentity, FrozenInputIdentity, ProviderVersion};
use precision_resource_bounds::ResourceBounds;

const CODE: [u8; 6] = [0xa1, 0x20, 0x10, 0x40, 0, 0xc3];

fn version(text: &str) -> ProviderVersion {
    ProviderVersion::new(text).unwrap()
}

#[test]
fn a_realisation_change_of_a_declaring_provider_keeps_the_namespace() {
    let mut declared = native_fixture(&CODE).recipe;
    declared.decoder.declared_semantics = Some(version("0.0.24"));
    let mut realised = declared.clone();
    realised.decoder.version = version("9.9.9");
    realised.decoder.artifact =
        ArtifactIdentity::new("another-build-of-the-same-semantics").unwrap();
    realised.artifact = ArtifactIdentity::new("another-realisation-artifact").unwrap();
    assert_eq!(declared.namespace().unwrap(), realised.namespace().unwrap());
}

#[test]
fn a_change_of_the_declared_semantics_moves_the_namespace() {
    let mut declared = native_fixture(&CODE).recipe;
    declared.decoder.declared_semantics = Some(version("0.0.24"));
    let mut moved = declared.clone();
    moved.decoder.declared_semantics = Some(version("0.0.25"));
    assert_ne!(declared.namespace().unwrap(), moved.namespace().unwrap());
}

#[test]
fn a_version_change_of_a_provider_declaring_no_semantics_moves_the_namespace() {
    let exact = native_fixture(&CODE).recipe;
    let mut moved = exact.clone();
    moved.decoder.version = version("9.9.9");
    assert_ne!(exact.namespace().unwrap(), moved.namespace().unwrap());
}

#[test]
fn a_frozen_input_change_moves_the_namespace() {
    let base = native_fixture(&CODE).recipe;
    let mut moved = base.clone();
    moved
        .decoder
        .frozen_inputs
        .push(FrozenInputIdentity::of_content(b"frozen-input"));
    assert_ne!(base.namespace().unwrap(), moved.namespace().unwrap());
}

fn published_ids(fixture: NativeFixture) -> (ClaimId, ConflictId) {
    let project = Project::new();
    let journal = &project.journal;
    journal
        .append(&select_request(&fixture.recipe))
        .unwrap()
        .continue_value()
        .expect("selected request");
    publish_fixture(journal, fixture);
    let snapshot = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("selected snapshot");
    let [published]: [Claim; 1] = snapshot
        .current_claims()
        .try_into()
        .expect("one selected native reference");
    let FactValue::CrossReferences { assertion } = published.content().value() else {
        panic!("one native reference expected")
    };
    let excluded = Claim::new(
        ClaimContent::builder()
            .bounds(&ResourceBounds::default())
            .element(published.content().element())
            .value(FactValue::CrossReferences {
                assertion: ReferenceAssertion::builder()
                    .reference(assertion.reference())
                    .membership(Membership::Excluded)
                    .build(),
            })
            .source(SourceClass::HumanDecision)
            .producer(
                Producer::builder()
                    .name(ProducerName::new("reference-reviewer").unwrap())
                    .version(ProducerVersion::new("1.0.0").unwrap())
                    .build(),
            )
            .attribution(person())
            .evidence(EvidenceClass::Exact)
            .build()
            .unwrap(),
    );
    let input = published.content().element().input().unwrap();
    let claim = published.id();
    let resolved = precision_claims::resolve(
        &[published, excluded],
        &precision_claims::Policy::default(),
        &[input],
    );
    let [conflict] = resolved.conflicts() else {
        panic!("the explicit exclusion must conflict with the selected reference")
    };
    assert!(conflict.claims().contains(&claim));
    (claim, conflict.id())
}

#[test]
fn a_new_product_version_preserves_the_published_reference_and_its_conflict() {
    let first = native_fixture(&CODE);
    let mut next = native_fixture(&CODE);
    let cache = &first.recipe.identity;
    next.recipe.identity = CacheIdentity::builder()
        .input(*cache.input())
        .producer(
            Producer::builder()
                .name(cache.producer().name().clone())
                .version(ProducerVersion::new("later-product").unwrap())
                .build(),
        )
        .configuration(cache.configuration())
        .build();
    assert_ne!(first.recipe.identity, next.recipe.identity);
    assert_eq!(
        first.recipe.namespace().unwrap(),
        next.recipe.namespace().unwrap()
    );
    assert_eq!(published_ids(first), published_ids(next));
}
