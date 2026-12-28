//! Image-location fields retain their declared wire numbers and validation rules.

use precision_contract_projection::{DescriptorModel, RuleScope, RuleValue, SourceInfo};

use crate::support::contract_sources;

fn location_model() -> DescriptorModel {
    let compiled = contract_sources()
        .compile(&["precision/location/v1/location.proto"], SourceInfo::Drop)
        .unwrap();
    DescriptorModel::from_bytes(compiled.bytes()).unwrap()
}

#[test]
fn image_stages_retain_their_wire_numbers() {
    let model = location_model();
    let stage = model
        .pool()
        .enum_by_name("precision.location.v1.ImageStage")
        .unwrap();
    let values: Vec<_> = stage
        .values()
        .iter()
        .map(|value| (value.name(), value.number()))
        .collect();
    assert_eq!(
        values,
        [
            ("IMAGE_STAGE_UNSPECIFIED", 0),
            ("IMAGE_STAGE_FILE_IMAGE", 1),
            ("IMAGE_STAGE_RUNTIME_IMAGE", 2),
        ]
    );
}

#[test]
fn location_messages_retain_their_field_numbers() {
    let model = location_model();
    for (name, expected) in [
        (
            "precision.location.v1.ElementRef",
            vec![("input", 1), ("stage", 2), ("address", 3)],
        ),
        (
            "precision.location.v1.StagedAddress",
            vec![("stage", 1), ("address", 2)],
        ),
        (
            "precision.location.v1.StagedRange",
            vec![("start", 1), ("length", 2)],
        ),
    ] {
        let message = model.message(name).unwrap();
        let fields: Vec<_> = message
            .fields()
            .iter()
            .map(|field| (field.name(), field.number()))
            .collect();
        assert_eq!(fields, expected, "{name}");
    }
}

#[test]
fn location_validation_rules_are_preserved_without_tightening() {
    let model = location_model();
    for (name, expected) in [
        (
            "precision.location.v1.ElementRef",
            vec![
                ("input", "string.len", RuleValue::Unsigned(64)),
                (
                    "input",
                    "string.pattern",
                    RuleValue::Text("^[0-9a-f]{64}$".to_owned()),
                ),
            ],
        ),
        (
            "precision.location.v1.StagedAddress",
            vec![
                ("stage", "enum.defined_only", RuleValue::Bool(true)),
                (
                    "stage",
                    "enum.not_in",
                    RuleValue::List(vec![RuleValue::Signed(0)]),
                ),
            ],
        ),
        (
            "precision.location.v1.StagedRange",
            vec![
                ("start", "field.required", RuleValue::Bool(true)),
                ("length", "uint64.gt", RuleValue::Unsigned(0)),
            ],
        ),
    ] {
        let mut actual = Vec::new();
        for field in model.message(name).unwrap().fields() {
            for rule in model.field_rules(field, field.name()).unwrap() {
                assert_eq!(rule.scope(), RuleScope::Field);
                actual.push((field.name(), rule.qualified_name(), rule.value().clone()));
            }
        }
        let expected: Vec<_> = expected
            .into_iter()
            .map(|(field, rule, value)| (field, rule.to_owned(), value))
            .collect();
        assert_eq!(actual, expected, "{name}");
    }
}
