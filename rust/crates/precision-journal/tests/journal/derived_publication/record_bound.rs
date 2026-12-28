use super::support::{native_selectors, select_request};
use crate::common::Project;
use crate::common::native_publication::native_fixture;
use precision_binary_model::ImageStage;
use precision_claims::{FactKind, ReadSelector};
use precision_journal::{PublicationOutcome, PublicationResources};
use precision_resource_bounds::ResourceBounds;

#[test]
fn a_claim_above_one_record_publishes_and_the_catalogue_advances() {
    let fixture = native_fixture(&[0xa1, 0x20, 0x10, 0x40, 0, 0xc3]);
    let largest_claim = precision_fixtures::largest_identity_encoding(&fixture.claims);
    let largest_claim_bytes = u64::try_from(largest_claim).unwrap();
    let record_size = largest_claim_bytes - 1;
    let project = Project::with_bounds(
        ResourceBounds::builder()
            .project_record_size_bytes(record_size)
            .build(),
    );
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
    let capability = project
        .journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let reads = fixture
        .certificate(&before, &native_selectors(&fixture.qualification))
        .unwrap();
    let outcome = project
        .journal
        .publish_namespace_fixture(
            &capability,
            before.revision(),
            fixture.claims,
            reads,
            fixture.qualification,
            &PublicationResources::builder()
                .producer(&fixture.run)
                .build(),
        )
        .unwrap();
    assert!(matches!(
        outcome,
        std::ops::ControlFlow::Continue(PublicationOutcome::Stored { .. })
    ));
    assert_ne!(
        project
            .journal
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("snapshot must complete")
            .revision(),
        before.revision()
    );
}

#[test]
fn a_certificate_read_above_the_record_size_is_still_read() {
    let fixture = native_fixture(&[0xa1, 0x20, 0x10, 0x40, 0, 0xc3]);
    let project = Project::new();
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
    let selectors = [ReadSelector::Enumeration {
        input: Some(fixture.recipe.request.input),
        stage: Some(ImageStage::FileImage),
        kind: FactKind::NoReturn,
    }];
    let reference = fixture.certificate(&before, &selectors).unwrap();
    assert_ne!(reference.observations(), []);
    let below_one_read = ResourceBounds::builder()
        .project_record_size_bytes(1)
        .build();
    let (_owner, context) = crate::common::native_publication::standalone_context(&below_one_read);
    let reads =
        crate::common::native_publication::read_scoped_certificate(&before, &selectors, &context)
            .unwrap();
    assert_eq!(reads.observations(), reference.observations());
}

#[test]
fn a_catalogue_total_is_not_bounded_by_the_project_record_count() {
    let fixture = native_fixture(&[0xa1, 0x20, 0x10, 0x40, 0, 0xc3]);
    let project = Project::with_bounds(ResourceBounds::builder().project_record_count(1).build());
    let before = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let capability = project
        .journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let mut selectors = native_selectors(&fixture.qualification);
    selectors.push(ReadSelector::Enumeration {
        input: Some(fixture.recipe.request.input),
        stage: Some(ImageStage::FileImage),
        kind: FactKind::NoReturn,
    });
    let reads = fixture.certificate(&before, &selectors).unwrap();
    assert!(
        fixture.claims.len() + reads.observations().len() > 1,
        "the namespace must hold more entries than one project record: claims {} reads {}",
        fixture.claims.len(),
        reads.observations().len()
    );
    let outcome = project
        .journal
        .publish_namespace_fixture(
            &capability,
            before.revision(),
            fixture.claims,
            reads,
            fixture.qualification,
            &PublicationResources::builder()
                .producer(&fixture.run)
                .build(),
        )
        .unwrap();
    assert!(matches!(
        outcome,
        std::ops::ControlFlow::Continue(PublicationOutcome::Stored { .. })
    ));
}

#[test]
fn a_read_certificate_charges_the_resolution_it_consults() {
    let fixture = native_fixture(&[0xa1, 0x20, 0x10, 0x40, 0, 0xc3]);
    let project = Project::new();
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
    let capability = project
        .journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let reads = fixture
        .certificate(&before, &native_selectors(&fixture.qualification))
        .unwrap();
    project
        .journal
        .publish_namespace_fixture(
            &capability,
            before.revision(),
            fixture.claims,
            reads,
            fixture.qualification,
            &PublicationResources::builder()
                .producer(&fixture.run)
                .build(),
        )
        .unwrap()
        .continue_value()
        .expect("publication must complete");
    let published = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let memory_refusal = |error| match error {
        precision_journal::JournalError::Derived(
            precision_journal::DerivedError::Bound(cause)
            | precision_journal::DerivedError::Graph(precision_pass_host::PassStop::Bound(cause)),
        ) => cause,
        other => panic!("unexpected certificate refusal: {other:?}"),
    };
    let admits = |limit| {
        let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
        let (_owner, context) = crate::common::native_publication::standalone_context(&bounds);
        match crate::common::native_publication::read_scoped_certificate(&before, &[], &context) {
            Ok(_) => true,
            Err(error) => {
                assert!(matches!(memory_refusal(error),
                    precision_resource_bounds::ResourceBoundError::LimitReached { bound: precision_resource_bounds::ResourceBound::PassMemory, limit: refused, attempted }
                    if refused == limit && attempted > limit));
                false
            }
        }
    };
    let (mut low, mut high) = (0_u64, 1_u64);
    while !admits(high) {
        high = high
            .checked_mul(2)
            .expect("empty view has a finite memory minimum");
    }
    while low + 1 < high {
        let middle = low + (high - low) / 2;
        if admits(middle) {
            high = middle;
        } else {
            low = middle;
        }
    }
    assert!(admits(high));
    let below_the_resolution = ResourceBounds::builder().pass_memory_bytes(high).build();
    let (_owner, context) =
        crate::common::native_publication::standalone_context(&below_the_resolution);
    let refusal =
        crate::common::native_publication::read_scoped_certificate(&published, &[], &context)
            .expect_err("a read with no selector still holds the resolution view");
    assert!(matches!(memory_refusal(refusal),
        precision_resource_bounds::ResourceBoundError::LimitReached { bound: precision_resource_bounds::ResourceBound::PassMemory, limit, attempted }
        if limit == high && attempted > high));
}
