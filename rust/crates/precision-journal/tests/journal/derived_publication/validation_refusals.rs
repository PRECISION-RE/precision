//! Refusals of a native publication whose claims disagree with its certificate and qualification.

use super::support::{native_output_error, native_selectors, publish_unselected, select_request};
use crate::common::Project;
use crate::common::native_publication::{NativeFixture, native_fixture};
use precision_binary_model::{FileOffset, StageAddress};
use precision_claims::{
    Claim, ClaimContent, Element, FactKey, FactKind, FactValue, OutputScope, ReadSelector,
    ReturnBehavior,
};
use precision_journal::{DerivedOutputError, JournalError, PublicationResources};
use precision_resource_bounds::ResourceBounds;

const CODE: [u8; 6] = [0xa1, 0x20, 0x10, 0x40, 0, 0xc3];

fn empty_no_return_witness() -> precision_binary_model::InputIdentity {
    let mut hasher = precision_binary_model::InputIdentityHasher::new();
    hasher.update(b"precision.no-return-facts.v1");
    hasher.update(&0_u64.to_be_bytes());
    hasher.finish()
}

#[cfg(feature = "test-support")]
#[test]
fn a_refused_candidate_preserves_cache_and_namespace_rows() {
    use precision_binary_model::InputIdentity;

    let project = Project::new();
    let fixture = native_fixture(&[0xe8, 0, 0x10, 0, 0, 0xc3]);
    assert_ne!(fixture.qualification.return_queries(), []);
    let before = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let victim = before.cache_key(
        fixture.recipe.identity.clone(),
        InputIdentity::of_content(b"victim"),
    );
    assert!(
        project
            .journal
            .cache_result(&victim, b"retained victim")
            .unwrap()
            .is_continue()
    );
    let offered = before.cache_key(fixture.recipe.identity.clone(), empty_no_return_witness());
    let capability = project
        .journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let reads = fixture.certificate(&before, &[]).unwrap();
    let tables = || {
        project
            .journal
            .with_store_read_for_tests(precision_fixtures::read_table_rows)
            .unwrap()
    };
    let retained = tables();
    let failure = project
        .journal
        .publish_native_candidate_fixture()
        .capability(&capability)
        .expected(before.revision())
        .claims(fixture.claims)
        .reads(reads)
        .qualification(fixture.qualification)
        .resources(
            &PublicationResources::builder()
                .producer(&fixture.run)
                .build(),
        )
        .cache((&offered, b"candidate payload"))
        .call()
        .unwrap_err();
    assert!(matches!(
        native_output_error(&failure),
        DerivedOutputError::MissingNativeRead { .. }
    ));
    assert_eq!(tables(), retained);
}

#[cfg(feature = "test-support")]
#[test]
fn a_candidate_cannot_publish_under_another_cache_identity() {
    use precision_binary_model::InputIdentity;

    let project = Project::new();
    let fixture = native_fixture(&CODE);
    let other = native_fixture(&[0xc3]);
    let before = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let key = before.cache_key(
        other.recipe.identity.clone(),
        InputIdentity::of_content(b"other"),
    );
    let capability = project
        .journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let reads = fixture
        .certificate(&before, &native_selectors(&fixture.qualification))
        .unwrap();
    let tables = || {
        project
            .journal
            .with_store_read_for_tests(precision_fixtures::read_table_rows)
            .unwrap()
    };
    let retained = tables();
    let failure = project
        .journal
        .publish_native_candidate_fixture()
        .capability(&capability)
        .expected(before.revision())
        .claims(fixture.claims)
        .reads(reads)
        .qualification(fixture.qualification)
        .resources(
            &PublicationResources::builder()
                .producer(&fixture.run)
                .build(),
        )
        .cache((&key, b"payload"))
        .call()
        .unwrap_err();
    assert!(matches!(
        native_output_error(&failure),
        DerivedOutputError::CacheIdentityMismatch
    ));
    assert_eq!(tables(), retained);
}

#[cfg(feature = "test-support")]
#[test]
fn a_candidate_cannot_publish_under_another_cache_incarnation() {
    use precision_binary_model::InputIdentity;

    let project = Project::new();
    let fixture = native_fixture(&CODE);
    let before = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let other = InputIdentity::of_content(b"another catalogue");
    let key = precision_journal::CacheKey::builder()
        .identity(fixture.recipe.identity.clone())
        .incarnation(other)
        .witness(InputIdentity::of_content(b"candidate"))
        .build();
    let capability = project
        .journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let reads = fixture
        .certificate(&before, &native_selectors(&fixture.qualification))
        .unwrap();
    let tables = || {
        project
            .journal
            .with_store_read_for_tests(precision_fixtures::read_table_rows)
            .unwrap()
    };
    let retained = tables();
    let failure = project
        .journal
        .publish_native_candidate_fixture()
        .capability(&capability)
        .expected(before.revision())
        .claims(fixture.claims)
        .reads(reads)
        .qualification(fixture.qualification)
        .resources(
            &PublicationResources::builder()
                .producer(&fixture.run)
                .build(),
        )
        .cache((&key, b"payload"))
        .call()
        .unwrap_err();
    assert!(
        matches!(native_output_error(&failure), DerivedOutputError::CacheIncarnationMismatch { expected, actual }
        if *expected == before.revision().incarnation && *actual == other)
    );
    assert_eq!(tables(), retained);
}

#[cfg(feature = "test-support")]
#[test]
fn a_candidate_cannot_publish_under_an_unrelated_cache_witness() {
    use precision_binary_model::InputIdentity;

    let project = Project::new();
    let fixture = native_fixture(&CODE);
    let before = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let expected = empty_no_return_witness();
    let actual = InputIdentity::of_content(b"unrelated witness");
    let key = before.cache_key(fixture.recipe.identity.clone(), actual);
    let capability = project
        .journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let reads = fixture
        .certificate(&before, &native_selectors(&fixture.qualification))
        .unwrap();
    let tables = || {
        project
            .journal
            .with_store_read_for_tests(precision_fixtures::read_table_rows)
            .unwrap()
    };
    let retained = tables();
    let failure = project
        .journal
        .publish_native_candidate_fixture()
        .capability(&capability)
        .expected(before.revision())
        .claims(fixture.claims)
        .reads(reads)
        .qualification(fixture.qualification)
        .resources(
            &PublicationResources::builder()
                .producer(&fixture.run)
                .build(),
        )
        .cache((&key, b"payload"))
        .call()
        .unwrap_err();
    assert!(
        matches!(native_output_error(&failure), DerivedOutputError::CacheWitnessMismatch { expected: found, actual: offered }
        if *found == expected && *offered == actual)
    );
    assert_eq!(tables(), retained);
}

#[test]
fn an_accepted_candidate_publishes_its_cache_and_namespace_together() {
    use precision_journal::{CacheWriteOutcome, PublicationOutcome};

    let project = Project::new();
    let fixture = native_fixture(&CODE);
    let before = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let key = before.cache_key(fixture.recipe.identity.clone(), empty_no_return_witness());
    let capability = project
        .journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let reads = fixture
        .certificate(&before, &native_selectors(&fixture.qualification))
        .unwrap();
    let (publication, cache) = project
        .journal
        .publish_native_candidate_fixture()
        .capability(&capability)
        .expected(before.revision())
        .claims(fixture.claims)
        .reads(reads)
        .qualification(fixture.qualification)
        .resources(
            &PublicationResources::builder()
                .producer(&fixture.run)
                .build(),
        )
        .cache((&key, b"accepted payload"))
        .call()
        .unwrap()
        .continue_value()
        .expect("publication must complete");
    assert!(matches!(publication, PublicationOutcome::Stored { .. }));
    assert_eq!(cache, Some(CacheWriteOutcome::Stored));
    assert_eq!(
        project
            .journal
            .cached_result(&key)
            .unwrap()
            .continue_value()
            .expect("cache read must complete")
            .as_deref(),
        Some(b"accepted payload".as_slice())
    );
    assert!(
        project
            .journal
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("snapshot must complete")
            .namespace_state(fixture.recipe.namespace().unwrap())
            .is_some()
    );
}

#[cfg(feature = "test-support")]
#[test]
fn cache_admission_refusal_abandons_the_staged_namespace() {
    use precision_journal::CacheError;
    use precision_resource_bounds::{ResourceBound, ResourceBoundError};

    const CACHE_LIMIT: u64 = 1024 * 1024;
    let bounds = ResourceBounds::builder()
        .derived_cache_size_bytes(CACHE_LIMIT)
        .build();
    let project = Project::with_bounds(bounds);
    let fixture = crate::common::native_publication::native_fixture_with_bounds(&CODE, &bounds);
    let before = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let key = before.cache_key(fixture.recipe.identity.clone(), empty_no_return_witness());
    let capability = project
        .journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let reads = fixture
        .certificate(&before, &native_selectors(&fixture.qualification))
        .unwrap();
    let tables = || {
        project
            .journal
            .with_store_read_for_tests(precision_fixtures::read_table_rows)
            .unwrap()
    };
    let retained = tables();
    let payload = vec![0_u8; usize::try_from(CACHE_LIMIT + 1).unwrap()];
    let failure = project
        .journal
        .publish_native_candidate_fixture()
        .capability(&capability)
        .expected(before.revision())
        .claims(fixture.claims)
        .reads(reads)
        .qualification(fixture.qualification)
        .resources(
            &PublicationResources::builder()
                .producer(&fixture.run)
                .build(),
        )
        .cache((&key, &payload))
        .call()
        .unwrap_err();
    assert!(
        matches!(&failure, JournalError::Cache(CacheError::Bound(ResourceBoundError::LimitReached {
        bound: ResourceBound::DerivedCacheSize, limit: CACHE_LIMIT, attempted,
    })) if *attempted > CACHE_LIMIT),
        "{failure:?}"
    );
    assert_eq!(tables(), retained);
}

/// Rebuilds `claim` over `element` with exactly the given dependency slots.
fn rebuilt(claim: &Claim, element: Element, dependencies: Vec<FactKey>) -> Claim {
    let content = claim.content();
    let rebuilt = ClaimContent::builder()
        .bounds(&ResourceBounds::default())
        .element(element)
        .value(content.value().clone())
        .source(content.source())
        .producer(content.producer().clone())
        .attribution(content.attribution().clone())
        .evidence(content.evidence())
        .dependencies(dependencies)
        .build()
        .unwrap();
    Claim::new(rebuilt)
}

/// Publishes `claims` over the fixture and returns the refusal, leaving the catalogue unchanged.
fn refused_publication(
    project: &Project,
    fixture: NativeFixture,
    claims: Vec<Claim>,
) -> JournalError {
    project
        .journal
        .append(&select_request(&fixture.recipe))
        .unwrap()
        .continue_value()
        .expect("selection must complete");
    let before = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let summary = project
        .journal
        .analysis_summary()
        .unwrap()
        .continue_value()
        .expect("summary must complete");
    let retained = before
        .retained_claims()
        .unwrap()
        .continue_value()
        .expect("claim read must complete");
    let owners = before
        .claim_owners()
        .unwrap()
        .continue_value()
        .expect("owner read must complete");
    let capability = project
        .journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let reads = fixture
        .certificate(&before, &native_selectors(&fixture.qualification))
        .unwrap();
    let failure = project
        .journal
        .publish_namespace_fixture(
            &capability,
            before.revision(),
            claims,
            reads,
            fixture.qualification,
            &PublicationResources::builder()
                .producer(&fixture.run)
                .build(),
        )
        .unwrap_err();
    let after = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    assert_eq!(after.revision(), before.revision());
    assert_eq!(
        project
            .journal
            .analysis_summary()
            .unwrap()
            .continue_value()
            .expect("summary must complete"),
        summary
    );
    assert_eq!(
        after
            .retained_claims()
            .unwrap()
            .continue_value()
            .expect("claim read must complete"),
        retained
    );
    assert_eq!(
        after
            .claim_owners()
            .unwrap()
            .continue_value()
            .expect("owner read must complete"),
        owners
    );
    failure
}

#[test]
fn a_native_recipe_cannot_register_a_no_return_output_scope() {
    let project = Project::new();
    publish_unselected(&project.journal, &CODE);
    let mut fixture = native_fixture(&CODE);
    let original_scope = fixture.recipe.scope[0].clone();
    let OutputScope::Address { kinds, .. } = &mut fixture.recipe.scope[0] else {
        panic!("native fixture has no address scope")
    };
    kinds.insert(FactKind::NoReturn);
    let offered_scope = fixture.recipe.scope.clone();
    let before = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let summary = project
        .journal
        .analysis_summary()
        .unwrap()
        .continue_value()
        .expect("summary must complete");
    let failure = project
        .journal
        .register_native_producer(fixture.recipe)
        .unwrap_err();
    assert!(matches!(
        native_output_error(&failure),
        DerivedOutputError::RecipeScope { expected, actual }
            if *expected == original_scope && *actual == offered_scope
    ));
    let after = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    assert_eq!(after.revision(), before.revision());
    assert_eq!(
        project
            .journal
            .analysis_summary()
            .unwrap()
            .continue_value()
            .expect("summary must complete"),
        summary
    );
    assert_eq!(
        after
            .retained_claims()
            .unwrap()
            .continue_value()
            .expect("claim read must complete"),
        before
            .retained_claims()
            .unwrap()
            .continue_value()
            .expect("claim read must complete")
    );
    assert_eq!(
        after
            .claim_owners()
            .unwrap()
            .continue_value()
            .expect("owner read must complete"),
        before
            .claim_owners()
            .unwrap()
            .continue_value()
            .expect("owner read must complete")
    );
}

#[test]
fn a_native_capability_cannot_publish_a_no_return_claim() {
    let project = Project::new();
    publish_unselected(&project.journal, &CODE);
    let fixture = native_fixture(&CODE);
    let original = fixture.claims[0].content();
    let claim = Claim::new(
        ClaimContent::builder()
            .bounds(&ResourceBounds::default())
            .element(original.element())
            .value(FactValue::NoReturn {
                behavior: ReturnBehavior::DoesNotReturn,
            })
            .source(original.source())
            .producer(original.producer().clone())
            .attribution(original.attribution().clone())
            .evidence(original.evidence())
            .dependencies(Vec::new())
            .build()
            .unwrap(),
    );
    let refused_id = claim.id();
    let refused_fact = claim.content().fact();
    let mut claims = fixture.claims.clone();
    claims.push(claim);
    let failure = refused_publication(&project, fixture, claims);
    assert!(matches!(
        native_output_error(&failure),
        DerivedOutputError::ClaimScope { claim, fact }
            if *claim == refused_id && *fact == refused_fact
    ));
}

#[test]
fn a_claim_listing_a_fact_outside_the_certificate_is_refused_before_publication() {
    let project = Project::new();
    let fixture = native_fixture(&CODE);
    let mut claims = fixture.claims.clone();
    let element = claims[0].content().element();
    let outside = FactKey::builder()
        .element(element)
        .kind(FactKind::NoReturn)
        .build();
    assert!(
        !native_selectors(&fixture.qualification)
            .iter()
            .any(|selector| matches!(selector, ReadSelector::Fact { fact } if *fact == outside))
    );
    claims[0] = rebuilt(&claims[0], element, vec![outside]);
    let failure = refused_publication(&project, fixture, claims);
    assert!(matches!(
        native_output_error(&failure),
        DerivedOutputError::MissingDependencyRead { .. }
    ));
}

#[test]
fn a_native_claim_without_a_witnessing_reference_is_refused() {
    let project = Project::new();
    let fixture = native_fixture(&CODE);
    let input = fixture.recipe.request.input;
    let mut claims = fixture.claims.clone();
    let unwitnessed = Element::new(input, StageAddress::FileImage(FileOffset::new(0x0000_0800)));
    claims[0] = rebuilt(&claims[0], unwitnessed, Vec::new());
    let failure = refused_publication(&project, fixture, claims);
    assert!(matches!(
        native_output_error(&failure),
        DerivedOutputError::MissingReferenceWitness { .. }
    ));
}

#[test]
fn a_reference_without_its_claim_is_refused() {
    let project = Project::new();
    let fixture = native_fixture(&CODE);
    let mut claims = fixture.claims.clone();
    assert_ne!(claims, []);
    claims.remove(0);
    let failure = refused_publication(&project, fixture, claims);
    assert!(matches!(
        native_output_error(&failure),
        DerivedOutputError::MissingReferenceClaim { .. }
    ));
}
