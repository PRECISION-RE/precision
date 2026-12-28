use std::error::Error;

use precision_claims::{
    Claim, ClaimContent, ConflictAcknowledgement, FactKey, FactKind, Policy, SourceClass, resolve,
};
use precision_project_format::{ConflictFile, ConflictFileError, EntityFile, EntityFileError};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

use crate::common::{element, input, name_claim};

fn dependent_name(name: &str) -> Claim {
    let bounds = ResourceBounds::builder().entry_count(300).build();
    let template = name_claim(1, name, SourceClass::HumanDecision, name);
    let content = template.content();
    Claim::new(
        ClaimContent::builder()
            .bounds(&bounds)
            .element(content.element())
            .value(content.value().clone())
            .source(content.source())
            .producer(content.producer().clone())
            .attribution(content.attribution().clone())
            .evidence(content.evidence())
            .dependencies(
                (0..300)
                    .map(|address| {
                        FactKey::builder()
                            .element(element(address))
                            .kind(FactKind::Name)
                            .build()
                    })
                    .collect(),
            )
            .build()
            .unwrap(),
    )
}

fn assert_claim_cause(error: &impl Error) {
    let source = error.source().unwrap();
    assert!(!source.is::<Box<precision_claims::ClaimError>>());
    let claim = source
        .downcast_ref::<precision_claims::ClaimError>()
        .unwrap();
    assert_eq!(
        claim.source().unwrap().downcast_ref::<ResourceBoundError>(),
        Some(&ResourceBoundError::LimitReached {
            bound: ResourceBound::EntryCount,
            limit: 299,
            attempted: 300,
        })
    );
}

#[test]
fn bounded_entity_and_review_codecs_admit_complete_stored_dependencies() {
    let mut claims = [dependent_name("first"), dependent_name("second")];
    claims.sort_by_key(Claim::id);
    let exact = ResourceBounds::builder().entry_count(300).build();
    let tight = ResourceBounds::builder().entry_count(299).build();
    let entity = EntityFile::builder()
        .element(element(1))
        .claims(claims.clone())
        .build()
        .unwrap();
    let bytes = entity.to_bytes_bounded(&exact).unwrap();
    assert_eq!(
        EntityFile::parse(element(1), &bytes, &exact).unwrap(),
        entity
    );
    assert_eq!(entity.to_bytes().unwrap(), bytes);
    assert_claim_cause(&entity.to_bytes_bounded(&tight).unwrap_err());
    assert_claim_cause(&EntityFile::parse(element(1), &bytes, &tight).unwrap_err());
    assert!(matches!(
        entity.to_bytes_bounded(&tight),
        Err(EntityFileError::Claim { .. })
    ));
    assert!(matches!(
        EntityFile::parse(element(1), &bytes, &tight),
        Err(EntityFileError::Claim { .. })
    ));

    let policy = Policy::default();
    let resolution = resolve(&claims, &policy, &[input()]);
    let conflict = resolution.conflicts()[0].clone();
    let kind_policy = policy.for_fact(&conflict.fact()).clone();
    let review = ConflictAcknowledgement::builder()
        .conflict(conflict.clone())
        .policy(kind_policy)
        .claims(claims.to_vec())
        .reviewed_by(claims[0].content().attribution().clone())
        .build()
        .unwrap();
    let file = ConflictFile::new(conflict.id(), [review]).unwrap();
    let bytes = file.to_bytes_bounded(&exact).unwrap();
    assert_eq!(
        ConflictFile::parse(conflict.id(), &bytes, &exact).unwrap(),
        file
    );
    assert_eq!(file.to_bytes().unwrap(), bytes);
    assert_claim_cause(&file.to_bytes_bounded(&tight).unwrap_err());
    assert_claim_cause(&ConflictFile::parse(conflict.id(), &bytes, &tight).unwrap_err());
    assert!(matches!(
        file.to_bytes_bounded(&tight),
        Err(ConflictFileError::Claim { .. })
    ));
    assert!(matches!(
        ConflictFile::parse(conflict.id(), &bytes, &tight),
        Err(ConflictFileError::Claim { .. })
    ));
}
