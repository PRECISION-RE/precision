//! The descriptor model: the registry options of the methods, the contract version and the documentation.

use precision_contract_projection::{
    DescriptorError, DescriptorModel, EffectClass, Idempotency, McpExposure, SourceInfo,
};

use crate::support::{
    FIXTURE_FILE, REGISTRY_FILE, contract_sources, fixture_model, fixture_sources,
    fixture_with_header, registry_source,
};

fn service_fixture() -> String {
    fixture_with_header(
        r#"
// Asks for a reply.
message PingRequest {
  // The text to send back.
  string text = 1;
}


message PingResponse {
  string text = 1;
}

// Services of the fixture.
service FixtureService {
  // Sends the text back.
  rpc Ping(PingRequest) returns (PingResponse) {
    option idempotency_level = NO_SIDE_EFFECTS;
    option (precision.registry.v1.operation) = {
      effect: EFFECT_CLASS_READ
      cli_name: "ping"
      mcp: MCP_EXPOSURE_TOOL
    };
  }

  rpc Store(PingRequest) returns (stream PingResponse) {
    option idempotency_level = IDEMPOTENT;
    option (precision.registry.v1.operation) = {
      effect: EFFECT_CLASS_WRITE
      cli_name: "store"
      mcp: MCP_EXPOSURE_NONE
      long_running: true
    };
  }

  rpc Bare(PingRequest) returns (PingResponse);

  rpc Partial(stream PingRequest) returns (PingResponse) {
    option (precision.registry.v1.operation) = { cli_name: "partial" };
  }
}
"#,
    )
}

fn response_budget_fixture(request_fields: &str, response_fields: &str) -> DescriptorModel {
    fixture_model(&fixture_with_header(&format!(
        "message Request {{ {request_fields} }}\nmessage Response {{ {response_fields} }}\nservice BudgetService {{ rpc Run(Request) returns (Response); }}"
    )))
}

#[test]
fn response_budget_capability_preserves_both_actual_names_independently_of_paging() {
    for paged in [false, true] {
        for (option, expected_json_name) in [
            ("", "maxResponseBytes"),
            ("[json_name = \"replyCapacity\"]", "replyCapacity"),
        ] {
            let paging_request = if paged {
                "int32 page_size = 2; string page_token = 3;"
            } else {
                ""
            };
            let paging_response = if paged {
                "string next_page_token = 1;"
            } else {
                ""
            };
            let model = response_budget_fixture(
                &format!("optional uint64 max_response_bytes = 1 {option}; {paging_request}"),
                paging_response,
            );
            let operation = model.operations().unwrap().remove(0);
            assert_eq!(model.is_paged(&operation), paged);
            let field = model.response_budget_field(&operation).unwrap();
            assert_eq!(field.proto_name(), "max_response_bytes");
            assert_eq!(field.json_name(), expected_json_name);
        }
    }
}

#[test]
fn response_budget_capability_requires_an_independent_present_unsigned64_field() {
    for fields in [
        "",
        "uint64 max_response_bytes = 1;",
        "optional int64 max_response_bytes = 1;",
        "optional uint32 max_response_bytes = 1;",
        "optional fixed64 max_response_bytes = 1;",
        "optional string max_response_bytes = 1;",
        "repeated uint64 max_response_bytes = 1;",
        "map<string, uint64> max_response_bytes = 1;",
        "oneof selection { uint64 max_response_bytes = 1; string target = 2; }",
        "optional uint64 another_capacity = 1;",
    ] {
        let model = response_budget_fixture(fields, "");
        let operation = model.operations().unwrap().remove(0);
        assert!(
            model.response_budget_field(&operation).is_none(),
            "{fields}"
        );
    }
}

#[test]
fn the_contract_version_is_read_from_the_registry_file() {
    let compiled = contract_sources()
        .compile(&[REGISTRY_FILE], SourceInfo::Drop)
        .unwrap();

    let version = DescriptorModel::from_bytes(compiled.bytes())
        .unwrap()
        .contract_version()
        .unwrap();

    assert_eq!(
        version,
        Some(
            registry_source()
                .declared_version()
                .unwrap()
                .parse::<semver::Version>()
                .unwrap()
        )
    );
}

#[test]
fn another_declared_version_is_read_as_declared() {
    for declared in ["1.2.3", "4.5.6-rc.1"] {
        let source = registry_source().declaring(declared).unwrap();
        let compiled = contract_sources()
            .with_virtual_file(REGISTRY_FILE, &source)
            .compile(&[REGISTRY_FILE], SourceInfo::Drop)
            .unwrap();

        let version = DescriptorModel::from_bytes(compiled.bytes())
            .unwrap()
            .contract_version()
            .unwrap();

        assert_eq!(version, Some(declared.parse::<semver::Version>().unwrap()));
    }
}

#[test]
fn a_version_that_is_not_semantic_is_refused_with_the_text() {
    let source = registry_source().declaring("one").unwrap();
    let compiled = contract_sources()
        .with_virtual_file(REGISTRY_FILE, &source)
        .compile(&[REGISTRY_FILE], SourceInfo::Drop)
        .unwrap();

    let refused = DescriptorModel::from_bytes(compiled.bytes())
        .unwrap()
        .contract_version();

    assert!(matches!(
        refused,
        Err(DescriptorError::ContractVersion { text, .. }) if text == "one"
    ));
}

#[test]
fn a_set_without_the_registry_file_declares_no_version() {
    let source = "syntax = \"proto3\";\npackage fixture.v1;\nmessage Empty {}\n";
    let compiled = fixture_sources(source)
        .compile(&[FIXTURE_FILE], SourceInfo::Drop)
        .unwrap();

    let version = DescriptorModel::from_bytes(compiled.bytes())
        .unwrap()
        .contract_version()
        .unwrap();

    assert_eq!(version, None);
}

#[test]
fn bytes_that_are_no_descriptor_set_are_refused() {
    let refused = DescriptorModel::from_bytes(&[0xFF, 0xFF, 0xFF]);

    assert!(matches!(refused, Err(DescriptorError::Pool(_))));
}

#[test]
fn every_method_is_an_operation_with_the_options_it_declares() {
    let operations = fixture_model(&service_fixture()).operations().unwrap();

    let names: Vec<String> = operations
        .iter()
        .map(precision_contract_projection::Operation::full_name)
        .collect();
    assert_eq!(
        names,
        [
            "fixture.v1.FixtureService.Ping",
            "fixture.v1.FixtureService.Store",
            "fixture.v1.FixtureService.Bare",
            "fixture.v1.FixtureService.Partial",
        ]
    );
}

#[test]
fn the_options_of_a_method_are_read_back_with_every_field() {
    let operations = fixture_model(&service_fixture()).operations().unwrap();

    let ping = operations[0].options().unwrap();
    assert_eq!(ping.effect(), EffectClass::Read);
    assert_eq!(ping.cli_name(), "ping");
    assert_eq!(ping.mcp(), McpExposure::Tool);
    assert!(!ping.long_running());
    let store = operations[1].options().unwrap();
    assert_eq!(store.effect(), EffectClass::Write);
    assert_eq!(store.cli_name(), "store");
    assert_eq!(store.mcp(), McpExposure::None);
    assert!(store.long_running());
}

#[test]
fn a_method_without_the_option_has_none() {
    let operations = fixture_model(&service_fixture()).operations().unwrap();

    assert_eq!(operations[2].options(), None);
}

#[test]
fn a_field_of_the_options_left_out_reads_as_its_zero_value() {
    let operations = fixture_model(&service_fixture()).operations().unwrap();

    let partial = operations[3].options().unwrap();
    assert_eq!(partial.effect(), EffectClass::Unspecified);
    assert_eq!(partial.mcp(), McpExposure::Unspecified);
    assert_eq!(partial.cli_name(), "partial");
}

#[test]
fn the_types_the_streaming_and_the_idempotency_of_a_method_are_read() {
    let operations = fixture_model(&service_fixture()).operations().unwrap();

    let ping = &operations[0];
    assert_eq!(ping.service(), "fixture.v1.FixtureService");
    assert_eq!(ping.method(), "Ping");
    assert_eq!(ping.path(), "/fixture.v1.FixtureService/Ping");
    assert_eq!(ping.input(), "fixture.v1.PingRequest");
    assert_eq!(ping.output(), "fixture.v1.PingResponse");
    assert!(!ping.client_streaming() && !ping.server_streaming());
    assert_eq!(ping.idempotency(), Idempotency::NoSideEffects);
    assert!(operations[1].server_streaming() && !operations[1].client_streaming());
    assert_eq!(operations[1].idempotency(), Idempotency::Idempotent);
    assert!(operations[3].client_streaming());
    assert_eq!(operations[3].idempotency(), Idempotency::Unknown);
}

#[test]
fn the_comments_written_before_the_elements_are_the_documentation() {
    let model = fixture_model(&service_fixture());

    assert_eq!(
        model.documentation("fixture.v1.PingRequest"),
        Some("Asks for a reply.")
    );
    assert_eq!(
        model.documentation("fixture.v1.PingRequest.text"),
        Some("The text to send back.")
    );
    assert_eq!(
        model.documentation("fixture.v1.FixtureService"),
        Some("Services of the fixture.")
    );
    assert_eq!(
        model.documentation("fixture.v1.FixtureService.Ping"),
        Some("Sends the text back.")
    );
    assert_eq!(model.documentation("fixture.v1.PingResponse"), None);
}

#[test]
fn the_documentation_of_an_enum_and_a_nested_message_is_found_by_full_name() {
    let model = fixture_model(&fixture_with_header(
        r"
message Outer {
  // The inner message.
  message Inner {}
  // The color.
  enum Color {
    // Not given.
    COLOR_UNSPECIFIED = 0;
  }
}
",
    ));

    assert_eq!(
        model.documentation("fixture.v1.Outer.Inner"),
        Some("The inner message.")
    );
    assert_eq!(
        model.documentation("fixture.v1.Outer.Color"),
        Some("The color.")
    );
    assert_eq!(
        model.documentation("fixture.v1.Outer.Color.COLOR_UNSPECIFIED"),
        Some("Not given.")
    );
}

#[test]
fn a_set_compiled_without_source_information_has_no_documentation() {
    let compiled = fixture_sources(&service_fixture())
        .compile(&[FIXTURE_FILE], SourceInfo::Drop)
        .unwrap();
    let model = DescriptorModel::from_bytes(compiled.bytes()).unwrap();

    assert_eq!(model.documentation("fixture.v1.PingRequest"), None);
    assert_eq!(model.operations().unwrap().len(), 4);
}

#[test]
fn response_offer_projection_uses_actual_aliases_presence_and_uint64_codec() {
    for json_name in ["maxResponseBytes", "replyCapacity"] {
        let model = response_budget_fixture(
            &format!(
                "optional uint64 max_response_bytes = 1 [json_name = {json_name:?}]; string label = 2;"
            ),
            "",
        );
        let operation = model.operations().unwrap().remove(0);
        let field = model.response_budget_field(&operation).unwrap();
        for name in ["max_response_bytes", json_name] {
            for (value, expected) in [
                ("null", 73),
                ("0", 0),
                ("\"0\"", 0),
                ("10", 10),
                ("\"1e1\"", 10),
                ("1e1", 10),
                ("\"18446744073709551615\"", 73),
                ("18446744073709551615", 73),
            ] {
                let body = format!("{{{name:?}:{value},\"label\":\"kept\"}}");
                let prepared = field.with_offer(&body, 73).unwrap();
                assert_eq!(prepared.offered_bytes(), Some(expected), "{body}");
                let actual: serde_json::Value = serde_json::from_str(prepared.body()).unwrap();
                assert_eq!(actual[json_name], expected.to_string());
                assert_eq!(actual["label"], "kept");
                assert!(actual.get("max_response_bytes").is_none());
            }
        }
        let absent = field.with_offer("{}", 73).unwrap();
        assert_eq!(absent.offered_bytes(), Some(73));
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(absent.body()).unwrap()[json_name],
            "73"
        );
        assert_eq!(field.with_offer("{}", 0).unwrap().offered_bytes(), Some(0));
        assert_eq!(field.clone(), field);
    }
}

#[test]
fn malformed_response_offers_remain_for_original_server_validation() {
    let model = response_budget_fixture("optional uint64 max_response_bytes = 1;", "");
    let operation = model.operations().unwrap().remove(0);
    let field = model.response_budget_field(&operation).unwrap();
    for body in [
        "[]",
        "null",
        "{",
        r#"{"maxResponseBytes":true}"#,
        r#"{"maxResponseBytes":-1}"#,
        r#"{"maxResponseBytes":1.5}"#,
        r#"{"maxResponseBytes":"18446744073709551616"}"#,
        r#"{"maxResponseBytes":"text"}"#,
        r#"{"maxResponseBytes":"1","max_response_bytes":"2"}"#,
        r#"{"maxResponseBytes":"1","maxResponseBytes":"2"}"#,
    ] {
        let prepared = field.with_offer(body, 73).unwrap();
        assert_eq!(prepared.offered_bytes(), None, "{body}");
        assert_eq!(prepared.body(), body);
    }
}
