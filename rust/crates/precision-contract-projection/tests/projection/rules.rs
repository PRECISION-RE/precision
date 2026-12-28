//! The validation rules read from a field and the catalog that gives each rule its projection status.

use buffa_descriptor::{FieldKind, SingularKind};
use precision_contract_projection::{
    DescriptorModel, RuleCatalog, RuleEntry, RuleScope, RuleStatus, RuleValue, SourceInfo,
};

use crate::support::{contract_sources, fixture_model, fixture_with_header};

const RULES_FIXTURE_BODY: &str = r"
message Subject {
  string name = 1 [(buf.validate.field).string = {min_len: 1, max_len: 64}];
  uint32 count = 2 [(buf.validate.field).uint32 = {gt: 0, lte: 100}];
  repeated string tags = 3 [(buf.validate.field).repeated = {max_items: 4, items: {string: {max_len: 8}}}];
  map<string, bytes> blobs = 4 [(buf.validate.field).map = {
    max_pairs: 2
    keys: {string: {max_len: 16}}
    values: {bytes: {max_len: 32}}
  }];
  string identifier = 5 [(buf.validate.field).required = true, (buf.validate.field).string.len = 10];
  int64 offset = 6 [(buf.validate.field).ignore = IGNORE_IF_ZERO_VALUE];
  string plain = 7;
}
";

fn subject_rules(field: &str) -> Vec<RuleEntry> {
    let model = fixture_model(&fixture_with_header(RULES_FIXTURE_BODY));
    let message = model.message("fixture.v1.Subject").unwrap();
    let descriptor = message.field_by_name(field).unwrap();
    model.field_rules(descriptor, field).unwrap()
}

fn entry(scope: RuleScope, group: &str, rule: &str, value: RuleValue) -> RuleEntry {
    RuleEntry::builder()
        .scope(scope)
        .group(group.to_owned())
        .rule(rule.to_owned())
        .value(value)
        .build()
}

#[test]
fn the_rules_of_a_string_field_are_read_with_their_values() {
    assert_eq!(
        subject_rules("name"),
        [
            entry(
                RuleScope::Field,
                "string",
                "min_len",
                RuleValue::Unsigned(1)
            ),
            entry(
                RuleScope::Field,
                "string",
                "max_len",
                RuleValue::Unsigned(64)
            ),
        ]
    );
}

#[test]
fn the_rules_of_a_numeric_field_are_read_with_their_values() {
    // The rules come in the order the validation file declares them: the upper bound before the lower.
    assert_eq!(
        subject_rules("count"),
        [
            entry(RuleScope::Field, "uint32", "lte", RuleValue::Unsigned(100)),
            entry(RuleScope::Field, "uint32", "gt", RuleValue::Unsigned(0)),
        ]
    );
}

#[test]
fn the_rules_of_the_elements_of_a_repeated_field_come_with_their_scope() {
    assert_eq!(
        subject_rules("tags"),
        [
            entry(
                RuleScope::Field,
                "repeated",
                "max_items",
                RuleValue::Unsigned(4)
            ),
            entry(
                RuleScope::Items,
                "string",
                "max_len",
                RuleValue::Unsigned(8)
            ),
        ]
    );
}

#[test]
fn the_rules_of_the_keys_and_values_of_a_map_field_come_with_their_scope() {
    assert_eq!(
        subject_rules("blobs"),
        [
            entry(RuleScope::Field, "map", "max_pairs", RuleValue::Unsigned(2)),
            entry(
                RuleScope::MapKeys,
                "string",
                "max_len",
                RuleValue::Unsigned(16)
            ),
            entry(
                RuleScope::MapValues,
                "bytes",
                "max_len",
                RuleValue::Unsigned(32)
            ),
        ]
    );
}

#[test]
fn the_rules_that_apply_to_any_type_are_in_the_field_family() {
    let rules = subject_rules("identifier");

    assert_eq!(
        rules,
        [
            entry(RuleScope::Field, "field", "required", RuleValue::Bool(true)),
            entry(RuleScope::Field, "string", "len", RuleValue::Unsigned(10)),
        ]
    );
}

#[test]
fn an_enum_valued_rule_is_read_by_the_name_of_its_value() {
    assert_eq!(
        subject_rules("offset"),
        [entry(
            RuleScope::Field,
            "field",
            "ignore",
            RuleValue::EnumName("IGNORE_IF_ZERO_VALUE".to_owned())
        )]
    );
}

#[test]
fn a_field_with_no_rule_gives_none() {
    assert_eq!(subject_rules("plain"), []);
}

#[test]
fn the_name_of_a_rule_is_its_family_a_dot_and_its_name() {
    assert_eq!(subject_rules("name")[0].qualified_name(), "string.min_len");
}

#[test]
fn a_rule_of_the_catalog_has_its_status() {
    assert_eq!(
        RuleCatalog::status_of("string", "min_len"),
        Some(RuleStatus::Exact)
    );
    assert_eq!(
        RuleCatalog::status_of("string", "max_len"),
        Some(RuleStatus::Exact)
    );
    assert_eq!(
        RuleCatalog::status_of("uint32", "gt"),
        Some(RuleStatus::Exact)
    );
    assert_eq!(
        RuleCatalog::status_of("double", "lte"),
        Some(RuleStatus::Exact)
    );
    assert_eq!(
        RuleCatalog::status_of("repeated", "max_items"),
        Some(RuleStatus::Exact)
    );
    assert_eq!(
        RuleCatalog::status_of("map", "max_pairs"),
        Some(RuleStatus::Exact)
    );
    assert_eq!(
        RuleCatalog::status_of("bool", "const"),
        Some(RuleStatus::Exact)
    );
}

#[test]
fn the_rules_json_schema_cannot_express_are_server_enforced() {
    assert_eq!(
        RuleCatalog::status_of("uint64", "gt"),
        Some(RuleStatus::ServerEnforced)
    );
    assert_eq!(
        RuleCatalog::status_of("bytes", "max_len"),
        Some(RuleStatus::ServerEnforced)
    );
    assert_eq!(
        RuleCatalog::status_of("string", "pattern"),
        Some(RuleStatus::ServerEnforced)
    );
    assert_eq!(
        RuleCatalog::status_of("field", "cel"),
        Some(RuleStatus::ServerEnforced)
    );
    assert_eq!(
        RuleCatalog::status_of("field", "required"),
        Some(RuleStatus::ServerEnforced)
    );
    assert_eq!(
        RuleCatalog::status_of("float", "finite"),
        Some(RuleStatus::ServerEnforced)
    );
}

#[test]
fn a_rule_the_catalog_does_not_list_has_no_status() {
    assert_eq!(RuleCatalog::status_of("string", "frobnicate"), None);
    assert_eq!(RuleCatalog::status_of("int32", "finite"), None);
    assert_eq!(RuleCatalog::status_of("nowhere", "min_len"), None);
    assert_eq!(RuleCatalog::status_of("any", "const"), None);
}

#[test]
fn the_catalog_gives_a_status_to_every_rule_of_the_validation_file() {
    let compiled = contract_sources()
        .compile(&["buf/validate/validate.proto"], SourceInfo::Drop)
        .unwrap();
    let model = DescriptorModel::from_bytes(compiled.bytes()).unwrap();
    let field_rules = model.message("buf.validate.FieldRules").unwrap();
    let mut checked = 0_usize;

    for family in field_rules.fields() {
        let FieldKind::Singular(SingularKind::Message(index)) = family.kind() else {
            // A rule that applies to any type: required, ignore, cel.
            assert!(
                RuleCatalog::status_of("field", family.name()).is_some(),
                "field.{}",
                family.name()
            );
            checked += 1;
            continue;
        };
        for rule in model.pool().message(index).fields() {
            if matches!(
                (family.name(), rule.name()),
                ("repeated", "items") | ("map", "keys" | "values")
            ) {
                // The rules of the elements, the keys and the values are read in their own scope.
                continue;
            }
            assert!(
                RuleCatalog::status_of(family.name(), rule.name()).is_some(),
                "{}.{} has no projection status",
                family.name(),
                rule.name()
            );
            checked += 1;
        }
    }

    assert!(checked > 100, "only {checked} rules were checked");
}
