//! A contract that breaks a guardrail, or bytes that are no descriptor set, never yield a registry.

use precision_contract_projection::GuardrailViolation;
use precision_registry::{OperationRegistry, RegistryError};

use crate::support::fixture_descriptor_set;

const WITHOUT_OPTIONS: &str = r"
message Request { string name = 1 [(buf.validate.field).string.max_len = 64]; }
message Reply { string text = 1 [(precision.registry.v1.text_origin) = TEXT_ORIGIN_PRODUCT]; }
service FixtureService {
  rpc Probe(Request) returns (Reply);
}
";

const WITH_OPTIONS: &str = r#"
message Request { string name = 1 [(buf.validate.field).string.max_len = 64]; }
message Reply { string text = 1 [(precision.registry.v1.text_origin) = TEXT_ORIGIN_PRODUCT]; }
service FixtureService {
  rpc Probe(Request) returns (Reply) {
    option idempotency_level = NO_SIDE_EFFECTS;
    option (precision.registry.v1.operation) = {
      effect: EFFECT_CLASS_READ
      cli_name: "probe"
      mcp: MCP_EXPOSURE_TOOL
    };
  }
}
"#;

#[test]
fn a_method_without_registry_options_refuses_the_registry_and_names_the_method() {
    let bytes = fixture_descriptor_set(WITHOUT_OPTIONS);

    let error = OperationRegistry::from_descriptor_set(&bytes).unwrap_err();

    let RegistryError::Guardrails(report) = error else {
        panic!("expected a guardrail refusal, got {error:?}");
    };
    assert_eq!(
        report.violations(),
        [GuardrailViolation::MethodWithoutOptions {
            method: "fixture.v1.FixtureService.Probe".to_owned(),
        }]
    );
}

#[test]
fn bytes_that_are_no_descriptor_set_are_refused_with_a_descriptor_error() {
    let error = OperationRegistry::from_descriptor_set(&[0xff, 0xff, 0xff]).unwrap_err();

    assert!(matches!(error, RegistryError::Descriptor(_)), "{error:?}");
}

#[test]
fn a_fixture_that_satisfies_the_guardrails_yields_one_operation_with_its_metadata() {
    let bytes = fixture_descriptor_set(WITH_OPTIONS);

    let registry = OperationRegistry::from_descriptor_set(&bytes).unwrap();

    assert_eq!(registry.len(), 1);
    let operation = registry.by_cli_name("probe").unwrap();
    assert_eq!(operation.path(), "/fixture.v1.FixtureService/Probe");
    assert_eq!(operation.request(), "fixture.v1.Request");
    assert_eq!(operation.response(), "fixture.v1.Reply");
}

#[test]
fn an_unpaged_operation_keeps_its_descriptor_response_budget_names() {
    let source = WITH_OPTIONS.replacen(
        "message Request {",
        "message Request { optional uint64 max_response_bytes = 2 [json_name = \"replyCapacity\"];",
        1,
    );
    let bytes = fixture_descriptor_set(&source);
    let registry = OperationRegistry::from_descriptor_set(&bytes).unwrap();
    let operation = registry.by_cli_name("probe").unwrap();
    assert!(!operation.paged());
    let budget = operation.response_budget().unwrap();
    assert_eq!(budget.proto_name(), "max_response_bytes");
    assert_eq!(budget.json_name(), "replyCapacity");
    assert_eq!(
        registry
            .by_path(&operation.path())
            .unwrap()
            .response_budget(),
        Some(budget)
    );
}
