//! Each validation rule the schema carries exactly refuses what the generated validator refuses; each rule only
//! the server enforces is described by the schema and refused by the validator.

use precision_contract_projection::SchemaProjector;
use protovalidate_buffa::Validate;
use serde_json::{Value, json};

use crate::precision::fixture::v1::{Enforced, Exact};
use crate::support::fixture_model;

fn schema_validator(message: &str) -> jsonschema::Validator {
    let schema = SchemaProjector::new(&fixture_model())
        .message_schema(message)
        .unwrap();
    jsonschema::draft202012::new(&schema).unwrap()
}

/// An instance of `Exact` that satisfies every rule.
fn valid_exact() -> Value {
    json!({
        "minText": "ab",
        "exactText": "abcd",
        "fixedText": "fixed",
        "chosenText": "a",
        "above": 11,
        "atLeast": 10,
        "ratio": 1.0,
        "mustBeTrue": true,
        "numbers": [1],
        "pairs": { "a": 1 },
    })
}

/// An instance of `Enforced` that satisfies every rule.
fn valid_enforced() -> Value {
    json!({
        "bigAbove": "11",
        "patternText": "abc",
        "blob": "AAECAwQF",
        "email": "a@example.com",
        "identifier": "id",
    })
}

fn with(mut base: Value, changes: &Value) -> Value {
    let target = base.as_object_mut().unwrap();
    for (key, value) in changes.as_object().unwrap() {
        target.insert(key.clone(), value.clone());
    }
    base
}

fn validator_accepts_exact(instance: &Value) -> bool {
    serde_json::from_value::<Exact>(instance.clone())
        .unwrap()
        .validate()
        .is_ok()
}

fn validator_accepts_enforced(instance: &Value) -> bool {
    serde_json::from_value::<Enforced>(instance.clone())
        .unwrap()
        .validate()
        .is_ok()
}

#[test]
fn the_base_instances_satisfy_the_schema_and_the_validator() {
    assert!(schema_validator("precision.fixture.v1.Exact").is_valid(&valid_exact()));
    assert!(validator_accepts_exact(&valid_exact()));
    assert!(schema_validator("precision.fixture.v1.Enforced").is_valid(&valid_enforced()));
    assert!(validator_accepts_enforced(&valid_enforced()));
}

/// One change to the valid instance of `Exact`, with the rule it exercises.
struct Case {
    rule: &'static str,
    changes: Value,
    valid: bool,
}

fn case(rule: &'static str, changes: Value, valid: bool) -> Case {
    Case {
        rule,
        changes,
        valid,
    }
}

fn exact_cases() -> Vec<Case> {
    vec![
        case("string.min_len", json!({ "minText": "ab" }), true),
        case("string.min_len", json!({ "minText": "a" }), false),
        case("string.max_len", json!({ "maxText": "abc" }), true),
        case("string.max_len", json!({ "maxText": "abcd" }), false),
        case("string.len", json!({ "exactText": "abcd" }), true),
        case("string.len", json!({ "exactText": "abc" }), false),
        case("string.len", json!({ "exactText": "abcde" }), false),
        case("string.const", json!({ "fixedText": "other" }), false),
        case("string.in", json!({ "chosenText": "b" }), true),
        case("string.in", json!({ "chosenText": "c" }), false),
        case("uint32.gt", json!({ "above": 10 }), false),
        case("uint32.gt", json!({ "above": 11 }), true),
        case("uint32.gte", json!({ "atLeast": 9 }), false),
        case("uint32.gte", json!({ "atLeast": 10 }), true),
        case("int32.lt", json!({ "below": 10 }), false),
        case("int32.lt", json!({ "below": 9 }), true),
        case("int32.lte", json!({ "atMost": 11 }), false),
        case("int32.lte", json!({ "atMost": 10 }), true),
        case("double.gte", json!({ "ratio": 0.25 }), false),
        case("double.lte", json!({ "ratio": 1.75 }), false),
        case("double.lte", json!({ "ratio": 1.5 }), true),
        case("bool.const", json!({ "mustBeTrue": false }), false),
        case("repeated.min_items", json!({ "numbers": [] }), false),
        case("repeated.max_items", json!({ "numbers": [1, 2, 3] }), false),
        case("repeated.max_items", json!({ "numbers": [1, 2] }), true),
        case("map.min_pairs", json!({ "pairs": {} }), false),
        case(
            "map.max_pairs",
            json!({ "pairs": { "a": 1, "b": 2, "c": 3 } }),
            false,
        ),
        case(
            "repeated.items string.min_len",
            json!({ "tags": [""] }),
            false,
        ),
        case(
            "repeated.items string.max_len",
            json!({ "tags": ["abcd"] }),
            false,
        ),
        case(
            "repeated.items string",
            json!({ "tags": ["a", "abc"] }),
            true,
        ),
        case(
            "map.keys string.min_len",
            json!({ "labels": { "": "a" } }),
            false,
        ),
        case(
            "map.keys string.max_len",
            json!({ "labels": { "abc": "a" } }),
            false,
        ),
        case(
            "map.values string.max_len",
            json!({ "labels": { "a": "abcd" } }),
            false,
        ),
        case(
            "map.keys and values string",
            json!({ "labels": { "ab": "abc" } }),
            true,
        ),
    ]
}

#[test]
fn each_exact_rule_refuses_in_the_schema_what_it_refuses_in_the_validator() {
    let schema = schema_validator("precision.fixture.v1.Exact");

    for case in exact_cases() {
        let instance = with(valid_exact(), &case.changes);

        assert_eq!(
            schema.is_valid(&instance),
            case.valid,
            "schema, {}: {}",
            case.rule,
            case.changes
        );
        assert_eq!(
            validator_accepts_exact(&instance),
            case.valid,
            "validator, {}: {}",
            case.rule,
            case.changes
        );
    }
}

#[test]
fn a_field_left_out_is_refused_by_the_schema_when_the_validator_refuses_its_default() {
    let schema = schema_validator("precision.fixture.v1.Exact");

    for field in [
        "minText",
        "exactText",
        "fixedText",
        "chosenText",
        "above",
        "atLeast",
        "ratio",
        "mustBeTrue",
        "numbers",
        "pairs",
    ] {
        let mut instance = valid_exact();
        instance.as_object_mut().unwrap().remove(field);

        assert!(!schema.is_valid(&instance), "schema, {field}");
        assert!(!validator_accepts_exact(&instance), "validator, {field}");
    }
}

#[test]
fn a_field_left_out_is_accepted_by_both_when_its_default_satisfies_its_rules() {
    let schema = schema_validator("precision.fixture.v1.Exact");

    for field in ["maxText", "below", "atMost", "tags", "labels"] {
        let mut instance = valid_exact();
        instance.as_object_mut().unwrap().remove(field);

        assert!(schema.is_valid(&instance), "schema, {field}");
        assert!(validator_accepts_exact(&instance), "validator, {field}");
    }
}

#[test]
fn a_rule_only_the_server_enforces_is_refused_by_the_validator_and_described_by_the_schema() {
    let schema = schema_validator("precision.fixture.v1.Enforced");
    let described = SchemaProjector::new(&fixture_model())
        .message_schema("precision.fixture.v1.Enforced")
        .unwrap();

    for (rule, field, changes) in [
        ("uint64.gt", "bigAbove", json!({ "bigAbove": "5" })),
        (
            "string.pattern",
            "patternText",
            json!({ "patternText": "NOT lower case" }),
        ),
        ("bytes.max_len", "blob", json!({ "blob": "AAECAwQFBg==" })),
        (
            "string.email",
            "email",
            json!({ "email": "not an address" }),
        ),
        ("field.required", "identifier", json!({ "identifier": "" })),
    ] {
        let instance = with(valid_enforced(), &changes);

        assert!(!validator_accepts_enforced(&instance), "validator, {rule}");
        let note = described["properties"][field]["x-server-enforced"].to_string();
        assert!(
            note.contains(rule.split_once('.').unwrap().1),
            "{rule}: {note}"
        );
        // The schema describes the rule and, for the decoded length of bytes, bounds the text; nothing else.
        if rule != "bytes.max_len" {
            assert!(schema.is_valid(&instance), "schema, {rule}");
        }
    }
}

#[test]
fn the_text_of_bytes_beyond_the_bound_is_refused_by_the_schema_too() {
    let schema = schema_validator("precision.fixture.v1.Enforced");
    let instance = with(valid_enforced(), &json!({ "blob": "AAECAwQFBgcICQoL" }));

    assert!(!schema.is_valid(&instance));
    assert!(!validator_accepts_enforced(&instance));
}

#[test]
fn qualified_enum_validators_accept_declared_values_and_reject_unknown_values() {
    use crate::precision::fixture::v1::DefinedEnum;
    let declared: DefinedEnum = serde_json::from_value(json!({"choice": 1})).unwrap();
    assert!(declared.validate().is_ok());
    for choice in [0, 2, -1] {
        let invalid: DefinedEnum = serde_json::from_value(json!({"choice": choice})).unwrap();
        assert!(invalid.validate().is_err());
    }
}

#[test]
fn semantic_field_properties_reject_unspecified_and_unknown_values() {
    use precision_contract::precision::types::v1::FieldComponent;
    for property in 1..=5 {
        let valid: FieldComponent =
            serde_json::from_value(json!({"index": u32::MAX, "property": property})).unwrap();
        assert!(valid.validate().is_ok());
    }
    for property in [0, 6, -1] {
        let invalid: FieldComponent =
            serde_json::from_value(json!({"index": 0, "property": property})).unwrap();
        assert!(invalid.validate().is_err());
    }
}
