//! The JSON Schema of a message: the `ProtoJSON` form of every kind of field.

use precision_contract_projection::{DescriptorModel, SchemaError, SchemaProjector};
use serde_json::{Value, json};

use crate::support::{fixture_model, fixture_with_header};

const KINDS_BODY: &str = r#"
import "google/protobuf/empty.proto";

enum Color {
  COLOR_UNSPECIFIED = 0;
  COLOR_RED = 1;
  COLOR_BLUE = 2;
}

// A message with a field of every kind.
message Kinds {
  int32 small = 1;
  uint32 small_unsigned = 2;
  int64 wide = 3;
  uint64 wide_unsigned = 4;
  sint64 wide_signed = 5;
  float single = 6;
  double double_precision = 7;
  bool flag = 8;
  string text = 9;
  bytes data = 10;
  Color color = 11;
  Nested nested = 12;
  repeated string names = 13;
  repeated Nested group = 14;
  map<string, int64> by_name = 15;
  map<uint32, string> by_number = 16;
  map<bool, string> by_flag = 17;
  map<int32, Nested> by_signed = 18;
  optional string maybe = 19;
  oneof choice {
    string symbol = 20;
    uint64 section_index = 21;
    bool automatic = 22;
  }
  oneof other {
    string label = 23;
    string title = 24;
  }
}

message Nested {
  string text = 1;
}

// A message that holds itself.
message Tree {
  string name = 1;
  repeated Tree children = 2;
  Tree parent = 3;
}

message Holder {
  google.protobuf.Empty nothing = 1;
}
"#;

fn kinds_model() -> DescriptorModel {
    fixture_model(&fixture_with_header(KINDS_BODY))
}

fn schema_of(model: &DescriptorModel, name: &str) -> Value {
    SchemaProjector::new(model).message_schema(name).unwrap()
}

fn kinds_schema() -> Value {
    schema_of(&kinds_model(), "fixture.v1.Kinds")
}

fn validator(schema: &Value) -> jsonschema::Validator {
    jsonschema::draft202012::new(schema).unwrap()
}

fn property<'a>(schema: &'a Value, name: &str) -> &'a Value {
    &schema["properties"][name]
}

#[test]
fn the_schema_is_a_2020_12_object_schema_with_closed_properties() {
    let schema = kinds_schema();

    assert_eq!(
        schema["$schema"],
        "https://json-schema.org/draft/2020-12/schema"
    );
    assert_eq!(schema["type"], "object");
    assert_eq!(schema["additionalProperties"], false);
    assert_eq!(
        schema["description"],
        "A message with a field of every kind."
    );
}

#[test]
fn the_property_names_are_the_lower_camel_case_json_names() {
    let schema = kinds_schema();
    let properties = schema["properties"].as_object().unwrap();

    assert!(properties.contains_key("smallUnsigned"));
    assert!(properties.contains_key("doublePrecision"));
    assert!(properties.contains_key("byName"));
    assert!(properties.contains_key("sectionIndex"));
    assert!(!properties.contains_key("small_unsigned"));
}

#[test]
fn a_64_bit_integer_is_a_decimal_string_and_a_number_is_refused() {
    let validator = validator(&kinds_schema());

    assert!(validator.is_valid(&json!({ "wide": "-9223372036854775808" })));
    assert!(validator.is_valid(&json!({ "wideUnsigned": "18446744073709551615" })));
    assert!(validator.is_valid(&json!({ "wideSigned": "0" })));
    assert!(!validator.is_valid(&json!({ "wide": 5 })));
    assert!(!validator.is_valid(&json!({ "wideUnsigned": "-1" })));
    assert!(!validator.is_valid(&json!({ "wide": "12a" })));
    assert!(!validator.is_valid(&json!({ "wideUnsigned": "184467440737095516150" })));
}

#[test]
fn a_32_bit_integer_is_a_number_within_its_range() {
    let validator = validator(&kinds_schema());

    assert!(validator.is_valid(&json!({ "small": -2_147_483_648_i64 })));
    assert!(validator.is_valid(&json!({ "small": 2_147_483_647 })));
    assert!(!validator.is_valid(&json!({ "small": 2_147_483_648_i64 })));
    assert!(validator.is_valid(&json!({ "smallUnsigned": 4_294_967_295_u64 })));
    assert!(!validator.is_valid(&json!({ "smallUnsigned": -1 })));
    assert!(!validator.is_valid(&json!({ "smallUnsigned": 4_294_967_296_u64 })));
    assert!(!validator.is_valid(&json!({ "small": "5" })));
    assert!(!validator.is_valid(&json!({ "small": 1.5 })));
}

#[test]
fn a_floating_point_value_is_a_number_or_one_of_the_three_non_finite_texts() {
    let validator = validator(&kinds_schema());

    assert!(validator.is_valid(&json!({ "single": 1.5 })));
    assert!(validator.is_valid(&json!({ "doublePrecision": "NaN" })));
    assert!(validator.is_valid(&json!({ "doublePrecision": "Infinity" })));
    assert!(validator.is_valid(&json!({ "doublePrecision": "-Infinity" })));
    assert!(!validator.is_valid(&json!({ "doublePrecision": "nan" })));
    assert!(!validator.is_valid(&json!({ "single": "1.5" })));
}

#[test]
fn a_boolean_a_string_and_bytes_have_their_json_types() {
    let schema = kinds_schema();
    let validator = validator(&schema);

    assert_eq!(property(&schema, "flag"), &json!({ "type": "boolean" }));
    assert_eq!(property(&schema, "text"), &json!({ "type": "string" }));
    assert_eq!(
        property(&schema, "data"),
        &json!({ "type": "string", "contentEncoding": "base64" })
    );
    assert!(validator.is_valid(&json!({ "flag": true, "text": "x", "data": "kMM=" })));
    assert!(!validator.is_valid(&json!({ "flag": "true" })));
    assert!(!validator.is_valid(&json!({ "text": 3 })));
    assert!(!validator.is_valid(&json!({ "data": 3 })));
}

#[test]
fn an_enum_is_one_of_the_names_of_its_values() {
    let schema = kinds_schema();
    let validator = validator(&schema);

    assert_eq!(
        property(&schema, "color"),
        &json!({ "type": "string", "enum": ["COLOR_UNSPECIFIED", "COLOR_RED", "COLOR_BLUE"] })
    );
    assert!(validator.is_valid(&json!({ "color": "COLOR_RED" })));
    assert!(!validator.is_valid(&json!({ "color": "COLOR_GREEN" })));
    assert!(!validator.is_valid(&json!({ "color": 1 })));
}

#[test]
fn a_nested_message_is_a_reference_to_its_definition() {
    let schema = kinds_schema();
    let validator = validator(&schema);

    assert_eq!(
        property(&schema, "nested")["$ref"],
        "#/$defs/fixture.v1.Nested"
    );
    assert_eq!(schema["$defs"]["fixture.v1.Nested"]["type"], "object");
    assert!(validator.is_valid(&json!({ "nested": { "text": "x" } })));
    assert!(!validator.is_valid(&json!({ "nested": { "other": "x" } })));
    assert!(!validator.is_valid(&json!({ "nested": "x" })));
}

#[test]
fn a_repeated_field_is_an_array_of_its_element_schema() {
    let schema = kinds_schema();
    let validator = validator(&schema);

    assert_eq!(property(&schema, "names")["type"], "array");
    assert!(validator.is_valid(&json!({ "names": ["a", "b"], "group": [{ "text": "x" }] })));
    assert!(!validator.is_valid(&json!({ "names": "a" })));
    assert!(!validator.is_valid(&json!({ "names": [1] })));
    assert!(!validator.is_valid(&json!({ "group": [{ "other": 1 }] })));
}

#[test]
fn a_map_is_an_object_whose_keys_are_the_text_of_its_key_type() {
    let validator = validator(&kinds_schema());

    assert!(validator.is_valid(&json!({ "byName": { "a": "5" } })));
    assert!(!validator.is_valid(&json!({ "byName": { "a": 5 } })));
    assert!(validator.is_valid(&json!({ "byNumber": { "12": "x" } })));
    assert!(!validator.is_valid(&json!({ "byNumber": { "-12": "x" } })));
    assert!(!validator.is_valid(&json!({ "byNumber": { "twelve": "x" } })));
    assert!(validator.is_valid(&json!({ "byFlag": { "true": "x", "false": "y" } })));
    assert!(!validator.is_valid(&json!({ "byFlag": { "yes": "x" } })));
    assert!(validator.is_valid(&json!({ "bySigned": { "-3": { "text": "x" } } })));
    assert!(!validator.is_valid(&json!({ "bySigned": { "3": { "text": 1 } } })));
}

#[test]
fn an_optional_field_is_a_plain_property() {
    let schema = kinds_schema();

    assert_eq!(property(&schema, "maybe"), &json!({ "type": "string" }));
    assert!(validator(&schema).is_valid(&json!({ "maybe": "x" })));
    assert!(validator(&schema).is_valid(&json!({})));
}

#[test]
fn at_most_one_member_of_a_oneof_may_be_set() {
    let validator = validator(&kinds_schema());

    assert!(validator.is_valid(&json!({ "symbol": "a" })));
    assert!(validator.is_valid(&json!({ "sectionIndex": "2" })));
    assert!(!validator.is_valid(&json!({ "symbol": "a", "sectionIndex": "2" })));
    assert!(!validator.is_valid(&json!({ "symbol": "a", "automatic": true })));
    assert!(!validator.is_valid(&json!({ "sectionIndex": "2", "automatic": true })));
}

#[test]
fn each_oneof_is_exclusive_on_its_own_only() {
    let validator = validator(&kinds_schema());

    assert!(validator.is_valid(&json!({ "symbol": "a", "label": "l" })));
    assert!(!validator.is_valid(&json!({ "label": "l", "title": "t" })));
}

#[test]
fn an_unknown_property_is_refused() {
    assert!(!validator(&kinds_schema()).is_valid(&json!({ "unknown": 1 })));
}

#[test]
fn a_message_that_holds_itself_has_a_definition_that_refers_to_itself() {
    let model = kinds_model();
    let schema = schema_of(&model, "fixture.v1.Tree");
    let validator = validator(&schema);

    assert_eq!(
        schema["$defs"]["fixture.v1.Tree"]["properties"]["parent"]["$ref"],
        "#/$defs/fixture.v1.Tree"
    );
    assert!(validator.is_valid(&json!({
        "name": "root",
        "children": [{ "name": "leaf", "children": [] }],
        "parent": { "name": "above" }
    })));
    assert!(!validator.is_valid(&json!({ "children": [{ "name": 3 }] })));
}

#[test]
fn the_empty_message_is_an_object_without_property() {
    let model = kinds_model();
    let schema = schema_of(&model, "fixture.v1.Holder");
    let validator = validator(&schema);

    assert!(validator.is_valid(&json!({ "nothing": {} })));
    assert!(!validator.is_valid(&json!({ "nothing": { "x": 1 } })));
}

#[test]
fn a_well_known_type_the_projection_does_not_publish_is_refused_by_name() {
    let model = fixture_model(&fixture_with_header(
        "import \"google/protobuf/timestamp.proto\";\nmessage Stamped { google.protobuf.Timestamp at = 1; }",
    ));

    let refused = SchemaProjector::new(&model).message_schema("fixture.v1.Stamped");

    assert!(matches!(
        refused,
        Err(SchemaError::UnsupportedWellKnownType { name }) if name == "google.protobuf.Timestamp"
    ));
}

#[test]
fn a_message_the_set_does_not_hold_is_refused_by_name() {
    let refused = SchemaProjector::new(&kinds_model()).message_schema("fixture.v1.Missing");

    assert!(matches!(
        refused,
        Err(SchemaError::UnknownMessage { name }) if name == "fixture.v1.Missing"
    ));
}

#[test]
fn the_comment_before_a_field_is_its_description() {
    let model = fixture_model(&fixture_with_header(
        "message Documented {\n  // The label shown to the user.\n  string label = 1;\n  string bare = 2;\n}",
    ));

    let schema = schema_of(&model, "fixture.v1.Documented");

    assert_eq!(
        schema["properties"]["label"]["description"],
        "The label shown to the user."
    );
    assert!(schema["properties"]["bare"].get("description").is_none());
}

#[test]
fn the_same_message_gives_the_same_schema_every_time() {
    let model = kinds_model();

    assert_eq!(
        schema_of(&model, "fixture.v1.Kinds"),
        schema_of(&model, "fixture.v1.Kinds")
    );
}

#[test]
fn the_schemas_of_an_operation_are_those_of_its_request_and_response() {
    let model = fixture_model(&fixture_with_header(
        r#"message Request { string name = 1 [(buf.validate.field).string.max_len = 8]; }
message Response { uint32 count = 1; }
service FixtureService {
  rpc Count(Request) returns (Response) {
    option idempotency_level = NO_SIDE_EFFECTS;
    option (precision.registry.v1.operation) = { effect: EFFECT_CLASS_READ cli_name: "count" mcp: MCP_EXPOSURE_TOOL };
  }
}"#,
    ));
    let projector = SchemaProjector::new(&model);
    let operation = model.operations().unwrap().remove(0);

    let schemas = projector.operation_schemas(&operation).unwrap();

    assert_eq!(
        schemas.input(),
        &projector.message_schema("fixture.v1.Request").unwrap()
    );
    assert_eq!(
        schemas.output(),
        &projector.message_schema("fixture.v1.Response").unwrap()
    );
}

#[test]
fn a_text_the_product_did_not_write_names_its_origin_on_its_values() {
    let model = fixture_model(&fixture_with_header(
        r"
message Origins {
  string digest = 1 [(precision.registry.v1.text_origin) = TEXT_ORIGIN_PRODUCT];
  string name = 2 [(precision.registry.v1.text_origin) = TEXT_ORIGIN_PROGRAM];
  repeated string notes = 3 [(precision.registry.v1.text_origin) = TEXT_ORIGIN_RECORD];
  map<uint32, string> messages = 4 [(precision.registry.v1.text_origin) = TEXT_ORIGIN_MIXED];
  bytes raw = 5 [(precision.registry.v1.text_origin) = TEXT_ORIGIN_PROGRAM];
  string undeclared = 6;
}
",
    ));
    let schema = SchemaProjector::new(&model)
        .message_schema("fixture.v1.Origins")
        .unwrap();
    let properties = &schema["properties"];

    assert_eq!(properties["digest"].get("x-text-origin"), None);
    assert_eq!(properties["undeclared"].get("x-text-origin"), None);
    assert_eq!(properties["name"]["x-text-origin"], json!("program"));
    assert_eq!(properties["raw"]["x-text-origin"], json!("program"));
    assert_eq!(properties["notes"].get("x-text-origin"), None);
    assert_eq!(
        properties["notes"]["items"]["x-text-origin"],
        json!("record")
    );
    assert_eq!(
        properties["messages"]["additionalProperties"]["x-text-origin"],
        json!("mixed")
    );
}
