//! The compatibility diff: each kind of change that can break a client of the earlier contract is reported, and a
//! change that cannot is not.

use precision_contract_projection::{
    CompatibilityDiff, CompatibilityReport, DescriptorModel, Incompatibility, SourceInfo,
};

use crate::support::{
    FIXTURE_FILE, contract_sources, fixture_in_package, fixture_model, fixture_sources,
};

const BASELINE_BODY: &str = r#"
enum Color {
  COLOR_UNSPECIFIED = 0;
  COLOR_RED = 1;
  COLOR_BLUE = 2;
  reserved 5;
  reserved "COLOR_OLD";
}

message Item {
  string name = 1 [(buf.validate.field).string = {min_len: 1, max_len: 10}];
  uint32 count = 2 [(buf.validate.field).uint32.lte = 100];
  repeated string tags = 3 [(buf.validate.field).repeated.items.string.max_len = 8];
  Color color = 4;
  oneof pick {
    string first = 5;
    string second = 6;
  }
  optional string note = 7;
  string kept = 8;
  string code = 12 [(buf.validate.field).string = {in: ["a", "b", "c"], not_in: ["x"]}];
  string pattern_text = 13 [(buf.validate.field).string.pattern = "^a"];
  string shown = 14 [(buf.validate.field).string.example = "one"];
  reserved 9 to 11;
  reserved "gone";
}

message Request {
  string key = 1 [(buf.validate.field).string.max_len = 8];
}

message Response {
  Item item = 1;
}

service Svc {
  rpc Get(Request) returns (Response) {
    option idempotency_level = NO_SIDE_EFFECTS;
    option (precision.registry.v1.operation) = {
      effect: EFFECT_CLASS_READ
      cli_name: "get"
      mcp: MCP_EXPOSURE_TOOL
    };
  }

  rpc Put(Item) returns (Response) {
    option (precision.registry.v1.operation) = {
      effect: EFFECT_CLASS_WRITE
      cli_name: "put"
      mcp: MCP_EXPOSURE_NONE
    };
  }
}
"#;

const PACKAGE: &str = "precision.fixture.v1";

fn baseline() -> String {
    fixture_in_package(PACKAGE, BASELINE_BODY)
}

/// The baseline with `from` replaced by `to`; `from` must be in the baseline.
fn changed(from: &str, to: &str) -> String {
    assert!(
        BASELINE_BODY.contains(from),
        "{from} is not in the baseline"
    );
    fixture_in_package(PACKAGE, &BASELINE_BODY.replace(from, to))
}

fn diff(baseline_source: &str, current_source: &str) -> CompatibilityReport {
    CompatibilityDiff::between(
        &fixture_model(baseline_source),
        &fixture_model(current_source),
    )
    .unwrap()
}

fn incompatibilities(current_source: &str) -> Vec<Incompatibility> {
    diff(&baseline(), current_source)
        .incompatibilities()
        .to_vec()
}

#[test]
fn a_contract_compared_with_itself_is_compatible() {
    let report = diff(&baseline(), &baseline());

    assert!(report.is_compatible(), "{report}");
    assert_eq!(report.to_string(), "");
}

#[test]
fn the_contract_of_the_repository_is_compatible_with_itself() {
    let compiled = contract_sources()
        .compile(&["precision/registry/v1/registry.proto"], SourceInfo::Drop)
        .unwrap();
    let model = DescriptorModel::from_bytes(compiled.bytes()).unwrap();

    assert!(
        CompatibilityDiff::between(&model, &model)
            .unwrap()
            .is_compatible()
    );
}

#[test]
fn additions_are_compatible() {
    let current = changed(
        "string kept = 8;",
        "string kept = 8;\n  string added = 20 [(buf.validate.field).string.max_len = 4];",
    )
    .replace(
        "message Response {",
        "message Extra { uint32 value = 1; }\nenum Shade { SHADE_UNSPECIFIED = 0; }\nmessage Response {",
    )
    .replace("COLOR_BLUE = 2;", "COLOR_BLUE = 2;\n  COLOR_GREEN = 3;")
    .replace(
        "  rpc Put(Item)",
        "  rpc Extra(Request) returns (Response) {\n    option (precision.registry.v1.operation) = { effect: EFFECT_CLASS_WRITE cli_name: \"extra\" mcp: MCP_EXPOSURE_NONE };\n  }\n  rpc Put(Item)",
    );

    let report = diff(&baseline(), &current);

    assert!(report.is_compatible(), "{report}");
}

#[test]
fn a_package_outside_the_contract_is_not_compared() {
    let before = fixture_in_package("other.v1", "message Thing { string text = 1; }");
    let after = fixture_in_package("other.v1", "message Thing { uint32 text = 1; }");

    assert!(diff(&before, &after).is_compatible());
}

#[test]
fn a_removed_message_is_reported() {
    let current = fixture_in_package(PACKAGE, "message Unrelated {}");

    let found = incompatibilities(&current);

    assert!(found.contains(&Incompatibility::MessageRemoved {
        message: "precision.fixture.v1.Item".to_owned()
    }));
}

#[test]
fn a_removed_field_is_reported_with_what_it_left_unreserved() {
    let found = incompatibilities(&changed("  string kept = 8;\n", ""));

    assert_eq!(
        found,
        [Incompatibility::FieldRemoved {
            message: "precision.fixture.v1.Item".to_owned(),
            field: "kept".to_owned(),
            number: 8,
            missing: "its number and its name"
        }]
    );
}

#[test]
fn a_removed_field_that_reserves_only_its_number_still_leaves_its_name() {
    let found = incompatibilities(&changed("  string kept = 8;\n", "  reserved 8;\n"));

    assert!(matches!(
        found.as_slice(),
        [Incompatibility::FieldRemoved {
            missing: "its name",
            ..
        }]
    ));
}

#[test]
fn a_removed_field_that_reserves_only_its_name_still_leaves_its_number() {
    let found = incompatibilities(&changed("  string kept = 8;\n", "  reserved \"kept\";\n"));

    assert!(matches!(
        found.as_slice(),
        [Incompatibility::FieldRemoved {
            missing: "its number",
            ..
        }]
    ));
}

#[test]
fn a_removed_field_that_reserves_its_number_and_its_name_is_compatible() {
    let report = diff(
        &baseline(),
        &changed(
            "  string kept = 8;\n",
            "  reserved 8;\n  reserved \"kept\";\n",
        ),
    );

    assert!(report.is_compatible(), "{report}");
}

#[test]
fn a_renumbered_field_is_reported() {
    let found = incompatibilities(&changed("string kept = 8;", "string kept = 18;"));

    assert!(found.contains(&Incompatibility::FieldRenumbered {
        message: "precision.fixture.v1.Item".to_owned(),
        field: "kept".to_owned(),
        before: 8,
        after: 18
    }));
}

#[test]
fn a_renamed_field_is_reported() {
    let found = incompatibilities(&changed("string kept = 8;", "string retained = 8;"));

    assert_eq!(
        found,
        [Incompatibility::FieldRenamed {
            message: "precision.fixture.v1.Item".to_owned(),
            number: 8,
            before: "kept".to_owned(),
            after: "retained".to_owned()
        }]
    );
}

#[test]
fn a_field_that_changes_type_or_shape_is_reported() {
    for (from, to, before, after) in [
        ("uint32 count = 2", "uint64 count = 2", "uint32", "uint64"),
        (
            "repeated string tags = 3",
            "string tags = 3",
            "repeated string",
            "string",
        ),
        (
            "Color color = 4",
            "Item color = 4",
            "precision.fixture.v1.Color",
            "precision.fixture.v1.Item",
        ),
    ] {
        let found = incompatibilities(&changed(from, to));

        assert!(
            found.iter().any(|incompatibility| matches!(
                incompatibility,
                Incompatibility::FieldTypeChanged { before: b, after: a, .. }
                    if b == before && a == after
            )),
            "{from}: {found:?}"
        );
    }
}

#[test]
fn a_field_that_leaves_its_oneof_is_reported() {
    let found = incompatibilities(&changed(
        "oneof pick {\n    string first = 5;\n    string second = 6;\n  }",
        "string first = 5;\n  string second = 6;",
    ));

    assert!(found.contains(&Incompatibility::FieldOneofChanged {
        message: "precision.fixture.v1.Item".to_owned(),
        field: "first".to_owned(),
        before: Some("pick".to_owned()),
        after: None
    }));
}

#[test]
fn a_field_that_changes_its_presence_is_reported() {
    let found = incompatibilities(&changed("optional string note = 7;", "string note = 7;"));

    assert!(matches!(
        found.as_slice(),
        [Incompatibility::FieldPresenceChanged { field, .. }] if field == "note"
    ));
}

#[test]
fn a_reserved_number_used_again_is_reported() {
    // The earlier version reserved 9 to 11; the new one drops the reservation and uses 10.
    let found = incompatibilities(&changed("  reserved 9 to 11;\n", "  string fresh = 10;\n"));

    assert!(found.contains(&Incompatibility::ReservedNumberReused {
        element: "precision.fixture.v1.Item".to_owned(),
        number: 10,
        user: "fresh".to_owned()
    }));
    assert!(found.contains(&Incompatibility::ReservationRemoved {
        element: "precision.fixture.v1.Item".to_owned(),
        reservation: "the numbers 9 to 11".to_owned()
    }));
}

#[test]
fn a_reserved_name_used_again_is_reported() {
    let found = incompatibilities(&changed("  reserved \"gone\";\n", "  string gone = 30;\n"));

    assert!(found.contains(&Incompatibility::ReservedNameReused {
        element: "precision.fixture.v1.Item".to_owned(),
        name: "gone".to_owned()
    }));
}

#[test]
fn a_reservation_dropped_is_reported_although_nothing_uses_it() {
    let found = incompatibilities(&changed("  reserved 9 to 11;\n", ""));

    assert_eq!(
        found,
        [Incompatibility::ReservationRemoved {
            element: "precision.fixture.v1.Item".to_owned(),
            reservation: "the numbers 9 to 11".to_owned()
        }]
    );
}

#[test]
fn a_reservation_that_grows_is_compatible() {
    let report = diff(
        &baseline(),
        &changed("  reserved 9 to 11;\n", "  reserved 9 to 11, 15;\n"),
    );

    assert!(report.is_compatible(), "{report}");
}

#[test]
fn a_reservation_split_in_two_ranges_that_cover_the_same_numbers_is_compatible() {
    let report = diff(
        &baseline(),
        &changed(
            "  reserved 9 to 11;\n",
            "  reserved 9 to 10;\n  reserved 11;\n",
        ),
    );

    assert!(report.is_compatible(), "{report}");
}

#[test]
fn a_removed_enum_is_reported() {
    let without_enum = BASELINE_BODY
        .replace(
            "enum Color {\n  COLOR_UNSPECIFIED = 0;\n  COLOR_RED = 1;\n  COLOR_BLUE = 2;\n  reserved 5;\n  reserved \"COLOR_OLD\";\n}\n",
            "enum Hue { HUE_UNSPECIFIED = 0; }\n",
        )
        .replace("Color color = 4;", "uint32 color = 4;");

    let found = incompatibilities(&fixture_in_package(PACKAGE, &without_enum));

    assert!(found.contains(&Incompatibility::EnumRemoved {
        enumeration: "precision.fixture.v1.Color".to_owned()
    }));
}

#[test]
fn a_removed_enum_value_is_reported_unless_its_number_and_name_are_reserved() {
    let removed = incompatibilities(&changed("  COLOR_BLUE = 2;\n", ""));
    let reserved = diff(
        &baseline(),
        &changed(
            "  COLOR_BLUE = 2;\n",
            "  reserved 2;\n  reserved \"COLOR_BLUE\";\n",
        ),
    );

    assert!(removed.contains(&Incompatibility::EnumValueRemoved {
        enumeration: "precision.fixture.v1.Color".to_owned(),
        value: "COLOR_BLUE".to_owned(),
        number: 2,
        missing: "its number and its name"
    }));
    assert!(reserved.is_compatible(), "{reserved}");
}

#[test]
fn an_enum_value_that_changes_number_or_name_is_reported() {
    let renumbered = incompatibilities(&changed("COLOR_BLUE = 2;", "COLOR_BLUE = 3;"));
    let renamed = incompatibilities(&changed("COLOR_BLUE = 2;", "COLOR_AZURE = 2;"));

    assert!(renumbered.contains(&Incompatibility::EnumValueRenumbered {
        enumeration: "precision.fixture.v1.Color".to_owned(),
        value: "COLOR_BLUE".to_owned(),
        before: 2,
        after: 3
    }));
    assert!(renamed.contains(&Incompatibility::EnumValueRenamed {
        enumeration: "precision.fixture.v1.Color".to_owned(),
        number: 2,
        before: "COLOR_BLUE".to_owned(),
        after: "COLOR_AZURE".to_owned()
    }));
}

#[test]
fn a_reserved_enum_number_used_again_is_reported() {
    let found = incompatibilities(&changed("  reserved 5;\n", "  COLOR_NEW = 5;\n"));

    assert!(found.contains(&Incompatibility::ReservedNumberReused {
        element: "precision.fixture.v1.Color".to_owned(),
        number: 5,
        user: "COLOR_NEW".to_owned()
    }));
}

#[test]
fn a_removed_service_or_method_is_reported() {
    let no_service = incompatibilities(&fixture_in_package(
        PACKAGE,
        &BASELINE_BODY.replace("service Svc", "service Other"),
    ));
    let no_method = incompatibilities(&changed(
        "  rpc Put(Item) returns (Response) {\n    option (precision.registry.v1.operation) = {\n      effect: EFFECT_CLASS_WRITE\n      cli_name: \"put\"\n      mcp: MCP_EXPOSURE_NONE\n    };\n  }\n",
        "",
    ));

    assert!(no_service.contains(&Incompatibility::ServiceRemoved {
        service: "precision.fixture.v1.Svc".to_owned()
    }));
    assert_eq!(
        no_method,
        [Incompatibility::MethodRemoved {
            method: "precision.fixture.v1.Svc.Put".to_owned()
        }]
    );
}

#[test]
fn a_method_that_changes_its_messages_or_streaming_is_reported() {
    let request = incompatibilities(&changed("rpc Get(Request)", "rpc Get(Item)"));
    let response = incompatibilities(&changed(
        "rpc Get(Request) returns (Response)",
        "rpc Get(Request) returns (Item)",
    ));
    let streaming = incompatibilities(&changed(
        "rpc Get(Request) returns (Response)",
        "rpc Get(Request) returns (stream Response)",
    ));

    assert!(request.contains(&Incompatibility::MethodTypeChanged {
        method: "precision.fixture.v1.Svc.Get".to_owned(),
        side: "request",
        before: "precision.fixture.v1.Request".to_owned(),
        after: "precision.fixture.v1.Item".to_owned()
    }));
    assert!(response.contains(&Incompatibility::MethodTypeChanged {
        method: "precision.fixture.v1.Svc.Get".to_owned(),
        side: "response",
        before: "precision.fixture.v1.Response".to_owned(),
        after: "precision.fixture.v1.Item".to_owned()
    }));
    assert!(
        streaming.contains(&Incompatibility::MethodStreamingChanged {
            method: "precision.fixture.v1.Svc.Get".to_owned()
        })
    );
}

#[test]
fn a_changed_effect_class_is_reported() {
    let found = incompatibilities(&changed(
        "effect: EFFECT_CLASS_WRITE",
        "effect: EFFECT_CLASS_REVERT",
    ));

    assert_eq!(
        found,
        [Incompatibility::OperationOptionChanged {
            method: "precision.fixture.v1.Svc.Put".to_owned(),
            option: "effect",
            before: "write".to_owned(),
            after: "revert".to_owned()
        }]
    );
}

#[test]
fn a_changed_command_name_mcp_exposure_or_long_running_flag_is_reported() {
    let name = incompatibilities(&changed("cli_name: \"put\"", "cli_name: \"store\""));
    let mcp = incompatibilities(&changed("mcp: MCP_EXPOSURE_NONE", "mcp: MCP_EXPOSURE_TOOL"));
    let long = incompatibilities(&changed(
        "mcp: MCP_EXPOSURE_NONE\n",
        "mcp: MCP_EXPOSURE_NONE\n      long_running: true\n",
    ));

    assert!(name.iter().any(|i| matches!(
        i,
        Incompatibility::OperationOptionChanged {
            option: "cli_name",
            ..
        }
    )));
    assert!(mcp.iter().any(|i| matches!(
        i,
        Incompatibility::OperationOptionChanged { option: "mcp", .. }
    )));
    assert!(long.iter().any(|i| matches!(
        i,
        Incompatibility::OperationOptionChanged {
            option: "long_running",
            ..
        }
    )));
}

#[test]
fn a_changed_idempotency_is_reported() {
    let found = incompatibilities(&changed(
        "option idempotency_level = NO_SIDE_EFFECTS;",
        "option idempotency_level = IDEMPOTENT;",
    ));

    assert!(found.iter().any(|i| matches!(
        i,
        Incompatibility::OperationOptionChanged {
            option: "idempotency",
            ..
        }
    )));
}

#[test]
fn registry_options_that_are_dropped_are_reported() {
    let found = incompatibilities(&changed(
        "    option (precision.registry.v1.operation) = {\n      effect: EFFECT_CLASS_WRITE\n      cli_name: \"put\"\n      mcp: MCP_EXPOSURE_NONE\n    };\n",
        "",
    ));

    assert!(found.contains(&Incompatibility::OperationOptionsRemoved {
        method: "precision.fixture.v1.Svc.Put".to_owned()
    }));
}

fn tightened(found: &[Incompatibility], field: &str, rule: &str) -> Option<(String, String)> {
    found
        .iter()
        .find_map(|incompatibility| match incompatibility {
            Incompatibility::ValidationRuleTightened {
                field: f,
                rule: r,
                before,
                after,
                ..
            } if f == field && r == rule => Some((before.clone(), after.clone())),
            _ => None,
        })
}

#[test]
fn a_raised_minimum_and_a_lowered_maximum_are_reported_as_tightened() {
    let minimum = incompatibilities(&changed("min_len: 1", "min_len: 2"));
    let maximum = incompatibilities(&changed("max_len: 10", "max_len: 5"));
    let bound = incompatibilities(&changed("uint32.lte = 100", "uint32.lte = 50"));

    assert_eq!(
        tightened(&minimum, "name", "string.min_len"),
        Some(("1".to_owned(), "2".to_owned()))
    );
    assert_eq!(
        tightened(&maximum, "name", "string.max_len"),
        Some(("10".to_owned(), "5".to_owned()))
    );
    assert_eq!(
        tightened(&bound, "count", "uint32.lte"),
        Some(("100".to_owned(), "50".to_owned()))
    );
}

#[test]
fn a_loosened_or_dropped_rule_is_compatible() {
    for (from, to) in [
        ("min_len: 1", "min_len: 0"),
        ("max_len: 10", "max_len: 20"),
        ("uint32.lte = 100", "uint32.lte = 200"),
        (", max_len: 10}", "}"),
        ("[(buf.validate.field).uint32.lte = 100]", ""),
    ] {
        let report = diff(&baseline(), &changed(from, to));

        assert!(report.is_compatible(), "{from} to {to}: {report}");
    }
}

#[test]
fn a_rule_added_to_an_existing_field_is_reported_as_tightened() {
    let found = incompatibilities(&changed(
        "optional string note = 7;",
        "optional string note = 7 [(buf.validate.field).string.max_len = 9];",
    ));

    assert_eq!(
        tightened(&found, "note", "string.max_len"),
        Some(("none".to_owned(), "9".to_owned()))
    );
}

#[test]
fn a_rule_over_the_elements_of_a_repeated_field_is_compared_in_its_scope() {
    let found = incompatibilities(&changed(
        "items.string.max_len = 8",
        "items.string.max_len = 4",
    ));

    assert_eq!(
        tightened(&found, "tags", "items: string.max_len"),
        Some(("8".to_owned(), "4".to_owned()))
    );
}

#[test]
fn a_smaller_set_of_allowed_values_is_tightened_and_a_larger_one_is_not() {
    let smaller = incompatibilities(&changed("in: [\"a\", \"b\", \"c\"]", "in: [\"a\", \"b\"]"));
    let larger = diff(
        &baseline(),
        &changed(
            "in: [\"a\", \"b\", \"c\"]",
            "in: [\"a\", \"b\", \"c\", \"d\"]",
        ),
    );

    assert!(tightened(&smaller, "code", "string.in").is_some());
    assert!(larger.is_compatible(), "{larger}");
}

#[test]
fn a_larger_set_of_refused_values_is_tightened_and_a_smaller_one_is_not() {
    let larger = incompatibilities(&changed("not_in: [\"x\"]", "not_in: [\"x\", \"y\"]"));
    let smaller = diff(&baseline(), &changed("not_in: [\"x\"]", "not_in: []"));

    assert!(tightened(&larger, "code", "string.not_in").is_some());
    assert!(smaller.is_compatible(), "{smaller}");
}

#[test]
fn a_rule_without_a_direction_that_changes_value_is_reported() {
    let found = incompatibilities(&changed("pattern = \"^a\"", "pattern = \"^b\""));

    assert!(tightened(&found, "pattern_text", "string.pattern").is_some());
}

#[test]
fn an_example_that_changes_is_compatible() {
    let report = diff(
        &baseline(),
        &changed("example = \"one\"", "example = \"two\""),
    );

    assert!(report.is_compatible(), "{report}");
}

#[test]
fn the_message_of_an_incompatibility_names_the_element_and_the_change() {
    let report = diff(
        &baseline(),
        &changed("string kept = 8;", "string kept = 18;"),
    );

    assert_eq!(
        report.to_string(),
        "the field kept of precision.fixture.v1.Item changed its number from 8 to 18\n"
    );
}

#[test]
fn sources_compiled_with_and_without_comments_are_compared_alike() {
    let source = baseline();
    let with_comments = fixture_sources(&source)
        .compile(&[FIXTURE_FILE], SourceInfo::Keep)
        .unwrap();
    let without_comments = fixture_sources(&source)
        .compile(&[FIXTURE_FILE], SourceInfo::Drop)
        .unwrap();

    let report = CompatibilityDiff::between(
        &DescriptorModel::from_bytes(without_comments.bytes()).unwrap(),
        &DescriptorModel::from_bytes(with_comments.bytes()).unwrap(),
    )
    .unwrap();

    assert!(report.is_compatible(), "{report}");
}
