//! The guardrails: every method declares its registry options, every string and bytes field of a request is
//! bounded, every validation rule has a projection status.

use precision_contract_projection::{
    BoundedKind, DescriptorModel, GuardrailChecker, GuardrailReport, GuardrailViolation,
    Idempotency, RuleScope, SourceInfo,
};

use crate::support::{
    FIXTURE_FILE, contract_root, contract_sources, fixture_model, fixture_with_header,
};

const RESPONSE: &str = "message Reply { string text = 1 [(precision.registry.v1.text_origin) = TEXT_ORIGIN_PRODUCT]; }\n";

/// A fixture with the request message `request` and one method `Probe` carrying `method_options`.
fn single_method(request: &str, method_options: &str) -> String {
    fixture_with_header(&format!(
        r"{RESPONSE}
{request}
service FixtureService {{
  rpc Probe(Request) returns (Reply) {{
{method_options}
  }}
}}
"
    ))
}

const READ_OPTIONS: &str = r#"
    option idempotency_level = NO_SIDE_EFFECTS;
    option (precision.registry.v1.operation) = {
      effect: EFFECT_CLASS_READ
      cli_name: "probe"
      mcp: MCP_EXPOSURE_TOOL
    };
"#;

fn check(source: &str) -> GuardrailReport {
    GuardrailChecker::check(&fixture_model(source)).unwrap()
}

fn violations(source: &str) -> Vec<GuardrailViolation> {
    check(source).violations().to_vec()
}

#[test]
fn a_contract_that_satisfies_every_guardrail_has_a_clean_report() {
    let report = check(&single_method(
        "message Request { string name = 1 [(buf.validate.field).string.max_len = 64]; }",
        READ_OPTIONS,
    ));

    assert!(report.is_clean(), "{report}");
    assert_eq!(report.to_string(), "");
}

#[test]
fn a_method_without_options_is_reported_by_name() {
    let found = violations(&single_method("message Request {}", ""));

    assert_eq!(
        found,
        [GuardrailViolation::MethodWithoutOptions {
            method: "fixture.v1.FixtureService.Probe".to_owned()
        }]
    );
}

#[test]
fn each_undeclared_field_of_the_options_is_reported() {
    let found = violations(&single_method(
        "message Request {}",
        r"option (precision.registry.v1.operation) = { long_running: true };",
    ));

    assert_eq!(
        found,
        [
            GuardrailViolation::OptionNotDeclared {
                method: "fixture.v1.FixtureService.Probe".to_owned(),
                option: "effect"
            },
            GuardrailViolation::OptionNotDeclared {
                method: "fixture.v1.FixtureService.Probe".to_owned(),
                option: "mcp"
            },
            GuardrailViolation::OptionNotDeclared {
                method: "fixture.v1.FixtureService.Probe".to_owned(),
                option: "cli_name"
            },
        ]
    );
}

#[test]
fn a_command_line_name_that_is_not_kebab_case_is_reported() {
    for name in [
        "Probe", "pro_be", "-probe", "pro--be", "probe-", "1probe", "pro be",
    ] {
        let options = format!(
            r#"option idempotency_level = NO_SIDE_EFFECTS;
    option (precision.registry.v1.operation) = {{
      effect: EFFECT_CLASS_READ
      cli_name: "{name}"
      mcp: MCP_EXPOSURE_TOOL
    }};"#
        );

        let found = violations(&single_method("message Request {}", &options));

        assert_eq!(
            found,
            [GuardrailViolation::CliNameNotKebabCase {
                method: "fixture.v1.FixtureService.Probe".to_owned(),
                name: name.to_owned()
            }],
            "{name}"
        );
    }
}

#[test]
fn a_kebab_case_name_with_digits_and_hyphens_is_accepted() {
    let options = r#"option idempotency_level = NO_SIDE_EFFECTS;
    option (precision.registry.v1.operation) = {
      effect: EFFECT_CLASS_READ
      cli_name: "tls-callbacks-2"
      mcp: MCP_EXPOSURE_TOOL
    };"#;

    assert!(check(&single_method("message Request {}", options)).is_clean());
}

#[test]
fn two_methods_with_one_command_line_name_are_reported_together() {
    let source = fixture_with_header(&format!(
        r#"{RESPONSE}
message Request {{}}
service FixtureService {{
  rpc First(Request) returns (Reply) {{
    option idempotency_level = NO_SIDE_EFFECTS;
    option (precision.registry.v1.operation) = {{ effect: EFFECT_CLASS_READ cli_name: "same" mcp: MCP_EXPOSURE_TOOL }};
  }}
  rpc Second(Request) returns (Reply) {{
    option idempotency_level = NO_SIDE_EFFECTS;
    option (precision.registry.v1.operation) = {{ effect: EFFECT_CLASS_READ cli_name: "same" mcp: MCP_EXPOSURE_NONE }};
  }}
}}
"#
    ));

    assert_eq!(
        violations(&source),
        [GuardrailViolation::CliNameShared {
            name: "same".to_owned(),
            methods: vec![
                "fixture.v1.FixtureService.First".to_owned(),
                "fixture.v1.FixtureService.Second".to_owned()
            ]
        }]
    );
}

#[test]
fn a_read_method_must_declare_that_it_has_no_side_effect() {
    for level in ["IDEMPOTENT", "IDEMPOTENCY_UNKNOWN"] {
        let options = format!(
            r#"option idempotency_level = {level};
    option (precision.registry.v1.operation) = {{
      effect: EFFECT_CLASS_READ
      cli_name: "probe"
      mcp: MCP_EXPOSURE_TOOL
    }};"#
        );

        let found = violations(&single_method("message Request {}", &options));

        let expected = if level == "IDEMPOTENT" {
            Idempotency::Idempotent
        } else {
            Idempotency::Unknown
        };
        assert_eq!(
            found,
            [GuardrailViolation::ReadWithSideEffects {
                method: "fixture.v1.FixtureService.Probe".to_owned(),
                idempotency: expected
            }]
        );
    }
}

#[test]
fn a_read_method_with_no_idempotency_option_is_reported() {
    let options = r#"option (precision.registry.v1.operation) = {
      effect: EFFECT_CLASS_READ
      cli_name: "probe"
      mcp: MCP_EXPOSURE_TOOL
    };"#;

    let found = violations(&single_method("message Request {}", options));

    assert!(matches!(
        found.as_slice(),
        [GuardrailViolation::ReadWithSideEffects {
            idempotency: Idempotency::Unknown,
            ..
        }]
    ));
}

#[test]
fn a_write_method_needs_no_idempotency_option() {
    let options = r#"option (precision.registry.v1.operation) = {
      effect: EFFECT_CLASS_WRITE
      cli_name: "probe"
      mcp: MCP_EXPOSURE_TOOL
    };"#;

    assert!(check(&single_method("message Request {}", options)).is_clean());
}

#[test]
fn an_unbounded_string_in_a_request_is_reported_with_its_message_and_field() {
    let found = violations(&single_method(
        "message Request { string name = 1; }",
        READ_OPTIONS,
    ));

    assert_eq!(
        found,
        [GuardrailViolation::UnboundedRequestField {
            message: "fixture.v1.Request".to_owned(),
            field: "name".to_owned(),
            kind: BoundedKind::String,
            scope: RuleScope::Field
        }]
    );
}

#[test]
fn an_unbounded_bytes_field_in_a_request_is_reported() {
    let found = violations(&single_method(
        "message Request { bytes payload = 1; }",
        READ_OPTIONS,
    ));

    assert_eq!(
        found,
        [GuardrailViolation::UnboundedRequestField {
            message: "fixture.v1.Request".to_owned(),
            field: "payload".to_owned(),
            kind: BoundedKind::Bytes,
            scope: RuleScope::Field
        }]
    );
}

#[test]
fn an_optional_string_is_a_string_field_too() {
    let found = violations(&single_method(
        "message Request { optional string label = 1; }",
        READ_OPTIONS,
    ));

    assert_eq!(found.len(), 1);
}

#[test]
fn each_rule_that_bounds_the_length_satisfies_the_guardrail() {
    for (declaration, rule) in [
        ("string name = 1", "string.max_len = 8"),
        ("string name = 1", "string.len = 8"),
        ("string name = 1", "string.max_bytes = 8"),
        ("string name = 1", "string.len_bytes = 8"),
        ("string name = 1", "string.const = \"x\""),
        ("string name = 1", "string.in = \"x\""),
        ("bytes name = 1", "bytes.max_len = 8"),
        ("bytes name = 1", "bytes.len = 8"),
        ("bytes name = 1", "bytes.const = \"x\""),
        ("bytes name = 1", "bytes.in = \"x\""),
    ] {
        let request = format!("message Request {{ {declaration} [(buf.validate.field).{rule}]; }}");

        let report = check(&single_method(&request, READ_OPTIONS));

        assert!(report.is_clean(), "{rule}: {report}");
    }
}

#[test]
fn a_rule_that_does_not_bound_the_length_does_not_satisfy_the_guardrail() {
    for rule in [
        "string.min_len = 1",
        "string.pattern = \"^a$\"",
        "string.email = true",
    ] {
        let request =
            format!("message Request {{ string name = 1 [(buf.validate.field).{rule}]; }}");

        let found = violations(&single_method(&request, READ_OPTIONS));

        assert_eq!(found.len(), 1, "{rule}");
    }
}

#[test]
fn the_elements_of_a_repeated_string_field_must_be_bounded() {
    let unbounded = violations(&single_method(
        "message Request { repeated string names = 1 [(buf.validate.field).repeated.max_items = 4]; }",
        READ_OPTIONS,
    ));
    let bounded = check(&single_method(
        "message Request { repeated string names = 1 [(buf.validate.field).repeated = {max_items: 4, items: {string: {max_len: 8}}}]; }",
        READ_OPTIONS,
    ));

    assert_eq!(
        unbounded,
        [GuardrailViolation::UnboundedRequestField {
            message: "fixture.v1.Request".to_owned(),
            field: "names".to_owned(),
            kind: BoundedKind::String,
            scope: RuleScope::Items
        }]
    );
    assert!(bounded.is_clean());
}

#[test]
fn the_keys_and_the_values_of_a_map_field_must_be_bounded() {
    let found = violations(&single_method(
        "message Request { map<string, bytes> blobs = 1; }",
        READ_OPTIONS,
    ));
    let bounded = check(&single_method(
        "message Request { map<string, bytes> blobs = 1 [(buf.validate.field).map = {keys: {string: {max_len: 4}}, values: {bytes: {max_len: 4}}}]; }",
        READ_OPTIONS,
    ));
    let integer_keys = check(&single_method(
        "message Request { map<uint32, uint32> numbers = 1; }",
        READ_OPTIONS,
    ));

    assert_eq!(
        found,
        [
            GuardrailViolation::UnboundedRequestField {
                message: "fixture.v1.Request".to_owned(),
                field: "blobs".to_owned(),
                kind: BoundedKind::String,
                scope: RuleScope::MapKeys
            },
            GuardrailViolation::UnboundedRequestField {
                message: "fixture.v1.Request".to_owned(),
                field: "blobs".to_owned(),
                kind: BoundedKind::Bytes,
                scope: RuleScope::MapValues
            }
        ]
    );
    assert!(bounded.is_clean());
    assert!(integer_keys.is_clean());
}

#[test]
fn a_field_of_a_nested_request_message_must_be_bounded_too() {
    let source = single_method(
        r"message Request { Inner inner = 1; repeated Inner more = 2; map<uint32, Inner> by_number = 3; }
message Inner { string text = 1; }",
        READ_OPTIONS,
    );

    let found = violations(&source);

    assert_eq!(
        found,
        [GuardrailViolation::UnboundedRequestField {
            message: "fixture.v1.Inner".to_owned(),
            field: "text".to_owned(),
            kind: BoundedKind::String,
            scope: RuleScope::Field
        }]
    );
}

#[test]
fn a_recursive_request_message_is_examined_once() {
    let source = single_method(
        "message Request { Request child = 1; string name = 2 [(buf.validate.field).string.max_len = 8]; }",
        READ_OPTIONS,
    );

    assert!(check(&source).is_clean());
}

#[test]
fn a_string_field_that_only_a_response_carries_is_not_examined() {
    let source = single_method(
        "message Request { uint32 count = 1; }\n\
         message Unrelated { string text = 1 [(precision.registry.v1.text_origin) = TEXT_ORIGIN_PRODUCT]; }",
        READ_OPTIONS,
    );

    assert!(check(&source).is_clean());
}

#[test]
fn a_text_field_of_an_answer_without_an_origin_is_reported() {
    let source = fixture_with_header(&format!(
        r"message Request {{}}
message Reply {{ Found found = 1; repeated bytes blobs = 2; map<string, uint32> counts = 3; }}
message Found {{ string name = 1; uint32 size = 2; }}
service FixtureService {{
  rpc Probe(Request) returns (Reply) {{
{READ_OPTIONS}
  }}
}}
"
    ));

    assert_eq!(
        violations(&source),
        [
            undeclared("fixture.v1.Reply", "blobs"),
            undeclared("fixture.v1.Reply", "counts"),
            undeclared("fixture.v1.Found", "name"),
        ]
    );
}

#[test]
fn a_message_no_method_names_declares_the_origin_of_its_text() {
    let source = single_method(
        "message Request {}\nmessage Refusal { optional string evidence = 1; }",
        READ_OPTIONS,
    );

    assert_eq!(
        violations(&source),
        [undeclared("fixture.v1.Refusal", "evidence")]
    );
}

#[test]
fn a_message_only_requests_carry_declares_no_origin() {
    let source = single_method(
        "message Request { Given given = 1; }\n\
         message Given { string name = 1 [(buf.validate.field).string.max_len = 8]; }",
        READ_OPTIONS,
    );

    assert!(check(&source).is_clean());
}

#[test]
fn a_message_a_request_and_an_answer_carry_declares_the_origin_of_its_text() {
    let source = fixture_with_header(&format!(
        r"message Shared {{ string name = 1 [(buf.validate.field).string.max_len = 8]; }}
message Request {{ Shared shared = 1; }}
message Reply {{ Shared shared = 1; }}
service FixtureService {{
  rpc Probe(Request) returns (Reply) {{
{READ_OPTIONS}
  }}
}}
"
    ));

    assert_eq!(
        violations(&source),
        [undeclared("fixture.v1.Shared", "name")]
    );
}

#[test]
fn an_origin_declared_as_unspecified_is_not_a_declaration() {
    let source = single_method(
        "message Request {}\n\
         message Other { string name = 1 [(precision.registry.v1.text_origin) = TEXT_ORIGIN_UNSPECIFIED]; }",
        READ_OPTIONS,
    );

    assert_eq!(
        violations(&source),
        [undeclared("fixture.v1.Other", "name")]
    );
}

#[test]
fn an_origin_on_a_field_without_text_is_reported() {
    let source = single_method(
        "message Request {}\n\
         message Other { uint32 size = 1 [(precision.registry.v1.text_origin) = TEXT_ORIGIN_PROGRAM]; }",
        READ_OPTIONS,
    );

    assert_eq!(
        violations(&source),
        [GuardrailViolation::TextOriginOnNonText {
            message: "fixture.v1.Other".to_owned(),
            field: "size".to_owned()
        }]
    );
}

#[test]
fn a_map_of_program_text_under_text_keys_is_reported() {
    let source = single_method(
        "message Request {}\n\
         message Other { map<string, string> names = 1 [(precision.registry.v1.text_origin) = TEXT_ORIGIN_PROGRAM]; }",
        READ_OPTIONS,
    );

    assert_eq!(
        violations(&source),
        [GuardrailViolation::UnmarkedMapKeys {
            message: "fixture.v1.Other".to_owned(),
            field: "names".to_owned()
        }]
    );
}

#[test]
fn a_product_text_a_request_supplies_without_a_pattern_or_a_closed_list_is_reported() {
    let source = fixture_with_header(&format!(
        r#"message Request {{ Shared shared = 1; }}
message Reply {{ Shared shared = 1; }}
message Shared {{
  string free = 1 [
    (precision.registry.v1.text_origin) = TEXT_ORIGIN_PRODUCT,
    (buf.validate.field).string.max_len = 8
  ];
  string shaped = 2 [
    (precision.registry.v1.text_origin) = TEXT_ORIGIN_PRODUCT,
    (buf.validate.field).string = {{pattern: "^[a-z]+$", max_len: 8}}
  ];
  repeated string listed = 3 [
    (precision.registry.v1.text_origin) = TEXT_ORIGIN_PRODUCT,
    (buf.validate.field).repeated.items.string = {{in: ["a", "b"]}}
  ];
  string recorded = 4 [
    (precision.registry.v1.text_origin) = TEXT_ORIGIN_RECORD,
    (buf.validate.field).string.max_len = 8
  ];
}}
service FixtureService {{
  rpc Probe(Request) returns (Reply) {{
{READ_OPTIONS}
  }}
}}
"#
    ));

    assert_eq!(
        violations(&source),
        [GuardrailViolation::ProductTextFromRequest {
            message: "fixture.v1.Shared".to_owned(),
            field: "free".to_owned()
        }]
    );
    assert_eq!(
        GuardrailChecker::open_product_texts(&fixture_model(&source)).unwrap(),
        ["fixture.v1.Shared.free"]
    );
}

#[test]
fn a_message_the_detail_of_a_refusal_carries_is_examined_like_an_answer() {
    let source = fixture_with_header(&format!(
        r"{RESPONSE}
message Request {{ Detail detail = 1; Sent sent = 2; }}
message Detail {{
  option (precision.registry.v1.refusal_detail) = true;
  Held held = 1;
}}
message Held {{ string cause = 1 [(buf.validate.field).string.max_len = 8]; }}
message Sent {{ string name = 1 [(buf.validate.field).string.max_len = 8]; }}
service FixtureService {{
  rpc Probe(Request) returns (Reply) {{
{READ_OPTIONS}
  }}
}}
"
    ));

    assert_eq!(
        violations(&source),
        [undeclared("fixture.v1.Held", "cause")]
    );
}

fn undeclared(message: &str, field: &str) -> GuardrailViolation {
    GuardrailViolation::TextOriginNotDeclared {
        message: message.to_owned(),
        field: field.to_owned(),
    }
}

#[test]
fn a_rule_without_a_projection_status_is_reported_with_its_field() {
    let unknown_rule = std::fs::read_to_string(contract_root().join("buf/validate/validate.proto"))
        .unwrap()
        .replace(
            "message StringRules {",
            "message StringRules {\n  optional bool frobnicate = 100;",
        );
    let source = single_method(
        "message Request { string name = 1 [(buf.validate.field).string = {max_len: 8, frobnicate: true}]; }",
        READ_OPTIONS,
    );
    let compiled = contract_sources()
        .with_virtual_file("buf/validate/validate.proto", &unknown_rule)
        .with_virtual_file(FIXTURE_FILE, &source)
        .compile(&[FIXTURE_FILE], SourceInfo::Drop)
        .unwrap();

    let report =
        GuardrailChecker::check(&DescriptorModel::from_bytes(compiled.bytes()).unwrap()).unwrap();

    assert_eq!(
        report.violations(),
        [GuardrailViolation::RuleWithoutStatus {
            message: "fixture.v1.Request".to_owned(),
            field: "name".to_owned(),
            rule: "string.frobnicate".to_owned()
        }]
    );
}

#[test]
fn a_contract_without_a_declared_version_is_reported() {
    let compiled = contract_sources()
        .with_virtual_file(
            FIXTURE_FILE,
            "syntax = \"proto3\";\npackage fixture.v1;\nmessage Empty {}\n",
        )
        .compile(&[FIXTURE_FILE], SourceInfo::Drop)
        .unwrap();

    let report =
        GuardrailChecker::check(&DescriptorModel::from_bytes(compiled.bytes()).unwrap()).unwrap();

    assert_eq!(
        report.violations(),
        [GuardrailViolation::ContractVersionNotDeclared]
    );
}

#[test]
fn every_violation_is_reported_not_only_the_first() {
    let source = single_method("message Request { string name = 1; bytes data = 2; }", "");

    let found = violations(&source);

    assert_eq!(found.len(), 3);
    assert!(matches!(
        found[0],
        GuardrailViolation::MethodWithoutOptions { .. }
    ));
}

#[test]
fn the_message_of_a_violation_names_the_element() {
    let report = check(&single_method(
        "message Request { string name = 1; }",
        READ_OPTIONS,
    ));

    assert_eq!(
        report.to_string(),
        "the string field name of the request message fixture.v1.Request has no bound on its length in the field scope\n"
    );
}
