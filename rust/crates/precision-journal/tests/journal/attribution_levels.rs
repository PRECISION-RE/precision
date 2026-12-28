//! The attribution an entry records is exactly what the tracking level keeps.

use precision_attribution::{AttributionEntry, TrackingLevel};
use precision_claims::SourceClass;
use precision_journal::Sequence;

use crate::common::{Project, assert_edit, name_claim, record, request};

#[test]
fn each_level_records_exactly_its_fields_in_the_journal() {
    let project = Project::new();
    let full = record("mcp", "operator", Some("model-test"));

    for (index, level) in TrackingLevel::ALL.into_iter().enumerate() {
        let claim = name_claim(0x1000 + index as u64, "name", SourceClass::HumanDecision);
        let attribution = level.project(&full);
        assert!(matches!(
            project
                .journal
                .append(&request(attribution.clone(), vec![assert_edit(&claim)]))
                .unwrap(),
            std::ops::ControlFlow::Continue(_)
        ));

        let entry = project
            .journal
            .entry(Sequence::new(index as u64 + 1))
            .unwrap()
            .unwrap();
        assert_eq!(entry.attribution(), &attribution, "{level}");
        let fields: Vec<_> = entry
            .attribution()
            .entries()
            .iter()
            .map(AttributionEntry::field)
            .collect();
        assert_eq!(fields, level.retained_fields(), "{level}");
    }
}

#[test]
fn a_reduced_entry_does_not_carry_the_author_or_the_model() {
    let project = Project::new();
    let full = record("mcp", "operator", Some("model-test"));
    let claim = name_claim(0x1000, "name", SourceClass::HumanDecision);
    assert!(matches!(
        project
            .journal
            .append(&request(
                TrackingLevel::Reduced.project(&full),
                vec![assert_edit(&claim)],
            ))
            .unwrap(),
        std::ops::ControlFlow::Continue(_)
    ));

    let entry = project.journal.entry(Sequence::new(1)).unwrap().unwrap();
    let json = serde_json::to_string(entry.attribution()).unwrap();

    assert!(json.contains("\"client\":\"mcp\""), "{json}");
    assert!(json.contains("\"decision_origin\":\"llm\""), "{json}");
    assert!(!json.contains("operator"), "{json}");
    assert!(!json.contains("model-test"), "{json}");
}

#[test]
fn a_minimal_entry_carries_the_client_only() {
    let project = Project::new();
    let full = record("gui", "operator", Some("model-test"));
    let claim = name_claim(0x1000, "name", SourceClass::HumanDecision);
    assert!(matches!(
        project
            .journal
            .append(&request(
                TrackingLevel::Minimal.project(&full),
                vec![assert_edit(&claim)],
            ))
            .unwrap(),
        std::ops::ControlFlow::Continue(_)
    ));

    let entry = project.journal.entry(Sequence::new(1)).unwrap().unwrap();
    let json = serde_json::to_string(entry.attribution()).unwrap();

    assert_eq!(json, r#"{"level":"minimal","client":"gui"}"#);
}
