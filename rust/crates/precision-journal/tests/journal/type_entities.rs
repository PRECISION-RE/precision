use crate::common::{Project, assert_request, name_claim, person};
use precision_claims::{Claim, ClaimContent, Element, SourceClass};
use precision_journal::Sequence;

fn type_claim() -> Claim {
    let original = name_claim(0x1000, "Node", SourceClass::HumanDecision);
    let content = original.content();
    let type_id = precision_types::TypeId::from_digest([1; 32]);
    Claim::new(
        ClaimContent::builder()
            .bounds(&precision_resource_bounds::ResourceBounds::default())
            .element(Element::Type { type_id })
            .value(content.value().clone())
            .source(content.source())
            .producer(content.producer().clone())
            .attribution(content.attribution().clone())
            .evidence(content.evidence())
            .build()
            .unwrap(),
    )
}

#[test]
fn independent_types_survive_restart_materialization_and_undo_redo_with_address_entities() {
    let project = Project::new();
    let claim = type_claim();
    let subject = claim.content().element();
    let address_claim = name_claim(0x1000, "address_name", SourceClass::HumanDecision);
    let claims = [claim.clone(), address_claim.clone()];
    project
        .journal
        .append(&assert_request(&claims))
        .unwrap()
        .continue_value()
        .expect("append completed");
    let file = project.journal.entity(subject).unwrap();
    let expected_bytes = file.to_bytes().unwrap();
    assert_eq!(file.claims(), std::slice::from_ref(&claim));
    assert_eq!(project.read_file_of(subject).unwrap(), expected_bytes);
    let subjects: Vec<_> = project
        .journal
        .entities()
        .unwrap()
        .iter()
        .map(precision_project_format::EntityFile::element)
        .collect();
    assert_eq!(subjects, [address_claim.content().element(), subject]);
    let reopened = project.reopened();
    assert_eq!(reopened.journal.entity(subject).unwrap().claims(), [claim]);
    assert_eq!(reopened.read_file_of(subject).unwrap(), expected_bytes);
    reopened
        .journal
        .revert(Sequence::new(1), None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed");
    assert!(reopened.journal.entity(subject).unwrap().is_empty());
    assert_eq!(reopened.read_file_of(subject), None);
    reopened
        .journal
        .revert(Sequence::new(2), None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed");
    assert_eq!(reopened.read_file_of(subject).unwrap(), expected_bytes);
    let final_open = reopened.reopened();
    assert_eq!(final_open.read_file_of(subject).unwrap(), expected_bytes);
}
