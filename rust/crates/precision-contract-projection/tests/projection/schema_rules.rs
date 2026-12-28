//! The validation rules in the JSON Schema: an exact rule is a keyword that refuses what the rule refuses, a rule
//! the server enforces is described and never turned into a keyword that could refuse more.

use precision_contract_projection::{
    DescriptorModel, RuleCatalog, RuleEntry, RuleProjection, RuleScope, RuleStatus, RuleValue,
    SchemaProjector,
};
use serde_json::{Value, json};

use crate::support::{fixture_model, fixture_with_header};

const RULES_BODY: &str = r#"
message Rules {
  string min_text = 1 [(buf.validate.field).string.min_len = 2];
  string max_text = 2 [(buf.validate.field).string.max_len = 3];
  string exact_text = 3 [(buf.validate.field).string.len = 4];
  string fixed_text = 4 [(buf.validate.field).string.const = "fixed"];
  string chosen_text = 5 [(buf.validate.field).string = {in: ["a", "b"]}];
  uint32 above = 6 [(buf.validate.field).uint32.gt = 10];
  uint32 at_least = 7 [(buf.validate.field).uint32.gte = 10];
  int32 below = 8 [(buf.validate.field).int32.lt = 10];
  int32 at_most = 9 [(buf.validate.field).int32.lte = 10];
  double ratio = 10 [(buf.validate.field).double = {gte: 0.5, lte: 1.5}];
  bool must_be_true = 11 [(buf.validate.field).bool.const = true];
  repeated uint32 numbers = 12 [(buf.validate.field).repeated = {min_items: 1, max_items: 2}];
  map<string, uint32> pairs = 13 [(buf.validate.field).map = {min_pairs: 1, max_pairs: 2}];
  repeated string tags = 14 [(buf.validate.field).repeated.items.string = {min_len: 1, max_len: 3}];
  map<string, string> labels = 15 [(buf.validate.field).map = {
    keys: {string: {min_len: 1, max_len: 2}}
    values: {string: {max_len: 3}}
  }];
  string with_example = 16 [(buf.validate.field).string.example = "sample"];
  uint64 big_example = 17 [(buf.validate.field).uint64.example = 7];
  uint64 big_above = 18 [(buf.validate.field).uint64.gt = 10];
  string pattern_text = 19 [(buf.validate.field).string.pattern = "^[a-z]+$"];
  bytes blob = 20 [(buf.validate.field).bytes.max_len = 6];
  string identifier = 21 [(buf.validate.field).required = true, (buf.validate.field).string.max_len = 5];
  // Names the user.
  string described = 22 [(buf.validate.field).string.email = true];
  optional string maybe_text = 23 [(buf.validate.field).string.min_len = 2];
  int32 below_zero = 24 [(buf.validate.field).int32.lt = 0];
  int32 at_most_minus_one = 25 [(buf.validate.field).int32.lte = -1];
  int32 above_minus_one = 26 [(buf.validate.field).int32.gt = -1];
}
"#;

fn rules_model() -> DescriptorModel {
    fixture_model(&fixture_with_header(RULES_BODY))
}

fn rules_schema() -> Value {
    SchemaProjector::new(&rules_model())
        .message_schema("fixture.v1.Rules")
        .unwrap()
}

fn validator() -> jsonschema::Validator {
    jsonschema::draft202012::new(&rules_schema()).unwrap()
}

/// An instance that satisfies every rule: the fields whose default breaks a rule are given a good value.
fn base_instance() -> Value {
    json!({
        "minText": "ab",
        "exactText": "abcd",
        "fixedText": "fixed",
        "chosenText": "a",
        "above": 11,
        "atLeast": 10,
        "belowZero": -1,
        "atMostMinusOne": -1,
        "ratio": 1.0,
        "mustBeTrue": true,
        "numbers": [1],
        "pairs": { "a": 1 },
    })
}

/// Whether the schema accepts the base instance with the properties of `changes` set over it.
fn accepts(changes: &Value) -> bool {
    let mut instance = base_instance();
    if let (Some(target), Some(source)) = (instance.as_object_mut(), changes.as_object()) {
        target.extend(
            source
                .iter()
                .map(|(key, value)| (key.clone(), value.clone())),
        );
    }
    validator().is_valid(&instance)
}

#[test]
fn the_length_rules_of_a_string_are_exact_keywords() {
    assert!(!accepts(&json!({ "minText": "a" })));
    assert!(accepts(&json!({ "minText": "ab" })));
    assert!(accepts(&json!({ "maxText": "abc" })));
    assert!(!accepts(&json!({ "maxText": "abcd" })));
    assert!(!accepts(&json!({ "exactText": "abc" })));
    assert!(accepts(&json!({ "exactText": "abcd" })));
    assert!(!accepts(&json!({ "exactText": "abcde" })));
}

#[test]
fn the_length_of_a_string_counts_code_points_as_the_validator_does() {
    // Three code points, six bytes: accepted by a maximum of three characters.
    assert!(accepts(&json!({ "maxText": "\u{e9}\u{e9}\u{e9}" })));
    assert!(!accepts(&json!({ "maxText": "\u{e9}\u{e9}\u{e9}\u{e9}" })));
    // One code point outside the basic plane is one character.
    assert!(accepts(
        &json!({ "exactText": "\u{1F600}\u{1F600}\u{1F600}\u{1F600}" })
    ));
}

#[test]
fn a_constant_and_a_set_of_choices_are_exact_keywords() {
    assert!(accepts(&json!({ "fixedText": "fixed" })));
    assert!(!accepts(&json!({ "fixedText": "other" })));
    assert!(accepts(&json!({ "chosenText": "a" })));
    assert!(accepts(&json!({ "chosenText": "b" })));
    assert!(!accepts(&json!({ "chosenText": "c" })));
}

#[test]
fn the_bounds_of_a_number_are_exact_keywords_with_their_exclusive_and_inclusive_forms() {
    assert!(!accepts(&json!({ "above": 10 })));
    assert!(accepts(&json!({ "above": 11 })));
    assert!(!accepts(&json!({ "atLeast": 9 })));
    assert!(accepts(&json!({ "atLeast": 10 })));
    assert!(accepts(&json!({ "below": 9 })));
    assert!(!accepts(&json!({ "below": 10 })));
    assert!(accepts(&json!({ "atMost": 10 })));
    assert!(!accepts(&json!({ "atMost": 11 })));
    assert!(!accepts(&json!({ "ratio": 0.25 })));
    assert!(accepts(&json!({ "ratio": 1.0 })));
    assert!(!accepts(&json!({ "ratio": 1.75 })));
}

#[test]
fn a_boolean_constant_is_an_exact_keyword() {
    assert!(accepts(&json!({ "mustBeTrue": true })));
    assert!(!accepts(&json!({ "mustBeTrue": false })));
}

#[test]
fn the_size_rules_of_a_repeated_field_and_a_map_are_exact_keywords() {
    assert!(!accepts(&json!({ "numbers": [] })));
    assert!(accepts(&json!({ "numbers": [1, 2] })));
    assert!(!accepts(&json!({ "numbers": [1, 2, 3] })));
    assert!(!accepts(&json!({ "pairs": {} })));
    assert!(accepts(&json!({ "pairs": { "a": 1, "b": 2 } })));
    assert!(!accepts(&json!({ "pairs": { "a": 1, "b": 2, "c": 3 } })));
}

#[test]
fn the_rules_of_the_elements_apply_to_each_element() {
    assert!(accepts(&json!({ "tags": ["a", "abc"] })));
    assert!(!accepts(&json!({ "tags": ["a", ""] })));
    assert!(!accepts(&json!({ "tags": ["abcd"] })));
}

#[test]
fn the_rules_of_the_keys_and_the_values_apply_to_each_key_and_value() {
    assert!(accepts(&json!({ "labels": { "a": "abc", "bb": "" } })));
    assert!(!accepts(&json!({ "labels": { "": "a" } })));
    assert!(!accepts(&json!({ "labels": { "abc": "a" } })));
    assert!(!accepts(&json!({ "labels": { "a": "abcd" } })));
}

#[test]
fn an_example_is_carried_as_an_example_and_refuses_nothing() {
    let schema = rules_schema();

    assert_eq!(
        schema["properties"]["withExample"]["examples"],
        json!(["sample"])
    );
    assert_eq!(schema["properties"]["bigExample"]["examples"], json!(["7"]));
    assert!(accepts(&json!({ "withExample": "anything" })));
}

#[test]
fn a_rule_over_a_64_bit_integer_is_described_and_refuses_nothing() {
    let schema = rules_schema();
    let node = &schema["properties"]["bigAbove"];

    assert!(accepts(&json!({ "bigAbove": "5" })));
    assert_eq!(node["x-server-enforced"], json!(["uint64.gt = 10"]));
    assert!(
        node["description"]
            .as_str()
            .unwrap()
            .contains("Enforced by the server and not expressed by this schema: uint64.gt = 10.")
    );
    assert!(node.get("exclusiveMinimum").is_none());
}

#[test]
fn a_pattern_is_described_and_refuses_nothing() {
    let schema = rules_schema();

    assert!(accepts(&json!({ "patternText": "NOT lower case" })));
    assert!(schema["properties"]["patternText"].get("pattern").is_none());
    assert_eq!(
        schema["properties"]["patternText"]["x-server-enforced"],
        json!(["string.pattern = \"^[a-z]+$\""])
    );
}

#[test]
fn the_decoded_length_of_bytes_is_described_and_the_base64_text_is_bounded() {
    let schema = rules_schema();
    let node = &schema["properties"]["blob"];

    // Six bytes are eight characters of padded base64.
    assert_eq!(node["maxLength"], 8);
    assert_eq!(node["x-server-enforced"], json!(["bytes.max_len = 6"]));
    assert!(accepts(&json!({ "blob": "AAECAwQF" })));
    assert!(!accepts(&json!({ "blob": "AAECAwQFBgc=" })));
}

#[test]
fn a_required_rule_is_described_beside_the_rules_that_are_exact() {
    let schema = rules_schema();
    let node = &schema["properties"]["identifier"];

    assert_eq!(node["maxLength"], 5);
    assert_eq!(node["x-server-enforced"], json!(["field.required = true"]));
    assert!(accepts(&json!({})));
}

#[test]
fn the_comment_and_the_server_rules_are_joined_in_the_description() {
    let schema = rules_schema();

    assert_eq!(
        schema["properties"]["described"]["description"],
        "Names the user.\nEnforced by the server and not expressed by this schema: string.email = true."
    );
}

#[test]
fn a_scoped_server_rule_names_its_scope() {
    let model = fixture_model(&fixture_with_header(
        r#"message Scoped { repeated string names = 1 [(buf.validate.field).repeated.items.string.pattern = "^a"]; }"#,
    ));

    let schema = SchemaProjector::new(&model)
        .message_schema("fixture.v1.Scoped")
        .unwrap();

    assert_eq!(
        schema["properties"]["names"]["x-server-enforced"],
        json!(["items: string.pattern = \"^a\""])
    );
}

/// A value for a rule of the family `group` named `rule`, shaped as the rule expects.
fn sample_entry(group: &str, rule: &str) -> RuleEntry {
    let value = match (group, rule) {
        (_, "in") | ("string", "example") => RuleValue::List(vec![RuleValue::Text("x".to_owned())]),
        ("bool", "example") => RuleValue::List(vec![RuleValue::Bool(true)]),
        ("bool", _) | ("enum", "defined_only") => RuleValue::Bool(true),
        ("string", "const") => RuleValue::Text("x".to_owned()),
        ("enum", "example") => RuleValue::List(vec![RuleValue::EnumName("NAME".to_owned())]),
        ("double" | "float", "example") => RuleValue::List(vec![RuleValue::Float(1.5)]),
        (_, "example") => RuleValue::List(vec![RuleValue::Unsigned(3)]),
        ("double" | "float", _) => RuleValue::Float(1.5),
        _ => RuleValue::Unsigned(3),
    };
    RuleEntry::builder()
        .scope(RuleScope::Field)
        .group(group.to_owned())
        .rule(rule.to_owned())
        .value(value)
        .build()
}

#[test]
fn every_exact_rule_of_the_catalog_has_a_keyword() {
    use buffa_descriptor::{FieldKind, SingularKind};
    let compiled = crate::support::contract_sources()
        .compile(
            &["buf/validate/validate.proto"],
            precision_contract_projection::SourceInfo::Drop,
        )
        .unwrap();
    let model = DescriptorModel::from_bytes(compiled.bytes()).unwrap();
    let field_rules = model.message("buf.validate.FieldRules").unwrap();
    let mut exact = 0_usize;

    for family in field_rules.fields() {
        let FieldKind::Singular(SingularKind::Message(index)) = family.kind() else {
            continue;
        };
        for rule in model.pool().message(index).fields() {
            if RuleCatalog::status_of(family.name(), rule.name()) != Some(RuleStatus::Exact) {
                continue;
            }
            let entry = sample_entry(family.name(), rule.name());
            assert!(
                RuleProjection::exact_keywords(&entry).is_some(),
                "{}.{} is exact and has no keyword",
                family.name(),
                rule.name()
            );
            exact += 1;
        }
    }

    assert!(exact > 40, "only {exact} exact rules were checked");
}

#[test]
fn a_server_enforced_rule_has_no_exact_keyword() {
    let entry = sample_entry("uint64", "gt");

    assert_eq!(RuleProjection::exact_keywords(&entry), None);
}

#[test]
fn the_base64_bound_of_n_bytes_is_the_padded_length() {
    assert_eq!(RuleProjection::base64_length_bound(0), 0);
    assert_eq!(RuleProjection::base64_length_bound(1), 4);
    assert_eq!(RuleProjection::base64_length_bound(3), 4);
    assert_eq!(RuleProjection::base64_length_bound(4), 8);
    assert_eq!(RuleProjection::base64_length_bound(6), 8);
    assert_eq!(RuleProjection::base64_length_bound(7), 12);
}

#[test]
fn the_base_instance_satisfies_the_schema() {
    assert!(accepts(&json!({})));
}

#[test]
fn a_field_whose_default_breaks_an_exact_rule_is_required() {
    let schema = rules_schema();

    assert_eq!(
        schema["required"],
        json!([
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
            "belowZero",
            "atMostMinusOne",
        ])
    );
}

#[test]
fn leaving_out_a_required_field_is_refused_as_the_server_refuses_its_default() {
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
        "belowZero",
        "atMostMinusOne",
    ] {
        let mut instance = base_instance();
        instance.as_object_mut().unwrap().remove(field);

        assert!(!validator().is_valid(&instance), "{field}");
    }
}

#[test]
fn a_field_whose_default_satisfies_its_rules_is_not_required() {
    let schema = rules_schema();
    let required = schema["required"].as_array().unwrap();

    for field in [
        "maxText",
        "below",
        "atMost",
        "tags",
        "labels",
        "aboveMinusOne",
        "identifier",
    ] {
        assert!(!required.contains(&json!(field)), "{field}");
    }
}

#[test]
fn a_field_with_presence_is_not_required_because_unset_it_has_no_value_to_check() {
    let schema = rules_schema();

    assert!(
        !schema["required"]
            .as_array()
            .unwrap()
            .contains(&json!("maybeText"))
    );
    assert!(accepts(&json!({})));
    assert!(!accepts(&json!({ "maybeText": "a" })));
    assert!(accepts(&json!({ "maybeText": "ab" })));
}

#[test]
fn a_schema_without_a_rule_the_default_breaks_has_no_required_property() {
    let model = fixture_model(&fixture_with_header(
        "message Plain { string text = 1; uint32 count = 2 [(buf.validate.field).uint32.lte = 5]; }",
    ));

    let schema = SchemaProjector::new(&model)
        .message_schema("fixture.v1.Plain")
        .unwrap();

    assert!(schema.get("required").is_none());
}
