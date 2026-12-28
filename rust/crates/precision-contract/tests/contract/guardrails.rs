//! The build refuses a contract that breaks a guardrail, and the contract of the repository satisfies them all.

use precision_contract_projection::{
    BoundedKind, GuardrailChecker, GuardrailViolation, RuleScope, SourceSet,
};

use crate::pipeline::output_names::{
    DESCRIPTOR_SET_FILE, VALIDATORS_DIRECTORY, VALIDATORS_INCLUDE_FILE, WIRE_DIRECTORY,
    WIRE_INCLUDE_FILE,
};
use crate::pipeline::{ContractPipeline, PipelineError};
use crate::support::{contract_model, contract_root};

const ENTRY: &str = "precision/probe/v1/probe.proto";

const HEADER: &str = "syntax = \"proto3\";\npackage precision.probe.v1;\nimport \"buf/validate/validate.proto\";\nimport \"precision/registry/v1/registry.proto\";\n";

fn probe_sources(body: &str) -> SourceSet {
    SourceSet::new()
        .with_directory(contract_root())
        .with_virtual_file(ENTRY, &format!("{HEADER}{body}"))
}

fn run(body: &str) -> (tempfile::TempDir, Result<(), PipelineError>) {
    let output = tempfile::tempdir().unwrap();
    let result = ContractPipeline::builder()
        .sources(probe_sources(body))
        .entry_files(vec![ENTRY.to_owned()])
        .output(output.path())
        .build()
        .run();
    (output, result)
}

const GOOD_BODY: &str = r#"
message ProbeRequest { string name = 1 [(buf.validate.field).string.max_len = 8]; }
message ProbeResponse { uint32 count = 1; }
service ProbeService {
  rpc Probe(ProbeRequest) returns (ProbeResponse) {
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
fn the_embedded_contract_satisfies_every_guardrail() {
    let report = GuardrailChecker::check(&contract_model()).unwrap();

    assert!(report.is_clean(), "{report}");
}

#[test]
fn a_package_cycle_is_refused_before_any_output_directory_is_created() {
    let sources = SourceSet::new()
        .with_directory(contract_root())
        .with_virtual_file(
            "alpha/root.proto",
            "syntax = \"proto3\"; package alpha; import \"beta/root.proto\"; message Root {}",
        )
        .with_virtual_file(
            "beta/root.proto",
            "syntax = \"proto3\"; package beta; import \"alpha/leaf.proto\"; message Root {}",
        )
        .with_virtual_file(
            "alpha/leaf.proto",
            "syntax = \"proto3\"; package alpha; message Leaf {}",
        );
    let scratch = tempfile::tempdir().unwrap();
    let output = scratch.path().join("generated");
    let result = ContractPipeline::builder()
        .sources(sources)
        .entry_files(vec![
            "precision/registry/v1/registry.proto".to_owned(),
            "alpha/root.proto".to_owned(),
        ])
        .output(&output)
        .build()
        .run();

    let Err(PipelineError::Guardrails(report)) = result else {
        panic!("the package cycle must refuse the build before generation");
    };
    assert_eq!(
        report.violations(),
        [GuardrailViolation::PackageImportCycle {
            packages: vec!["alpha".to_owned(), "beta".to_owned()],
        }]
    );
    assert!(!output.exists());
}

#[test]
fn a_contract_that_satisfies_the_guardrails_builds_and_writes_everything_the_crate_embeds() {
    let (output, result) = run(GOOD_BODY);

    result.unwrap();
    assert!(output.path().join(DESCRIPTOR_SET_FILE).is_file());
    assert!(
        output
            .path()
            .join(WIRE_DIRECTORY)
            .join(WIRE_INCLUDE_FILE)
            .is_file()
    );
    assert!(output.path().join(VALIDATORS_INCLUDE_FILE).is_file());
    assert!(
        output
            .path()
            .join(VALIDATORS_DIRECTORY)
            .join("precision.probe.v1.validate.rs")
            .is_file()
    );
}

#[test]
fn a_method_without_the_registry_options_fails_the_build_naming_the_method() {
    let body = GOOD_BODY.replace(
        "    option idempotency_level = NO_SIDE_EFFECTS;\n    option (precision.registry.v1.operation) = {\n      effect: EFFECT_CLASS_READ\n      cli_name: \"probe\"\n      mcp: MCP_EXPOSURE_TOOL\n    };\n",
        "",
    );

    let (output, result) = run(&body);

    let Err(PipelineError::Guardrails(report)) = result else {
        panic!("the build must fail on the guardrails");
    };
    assert_eq!(
        report.violations(),
        [GuardrailViolation::MethodWithoutOptions {
            method: "precision.probe.v1.ProbeService.Probe".to_owned()
        }]
    );
    assert!(
        !output.path().join(DESCRIPTOR_SET_FILE).exists(),
        "nothing is generated"
    );
}

#[test]
fn an_unbounded_request_string_fails_the_build_naming_the_message_and_the_field() {
    let body = GOOD_BODY.replace(
        "string name = 1 [(buf.validate.field).string.max_len = 8];",
        "string name = 1;",
    );

    let (_output, result) = run(&body);

    let Err(PipelineError::Guardrails(report)) = result else {
        panic!("the build must fail on the guardrails");
    };
    assert_eq!(
        report.violations(),
        [GuardrailViolation::UnboundedRequestField {
            message: "precision.probe.v1.ProbeRequest".to_owned(),
            field: "name".to_owned(),
            kind: BoundedKind::String,
            scope: RuleScope::Field
        }]
    );
}

#[test]
fn an_unbounded_request_bytes_field_fails_the_build() {
    let body = GOOD_BODY.replace(
        "string name = 1 [(buf.validate.field).string.max_len = 8];",
        "bytes payload = 1;",
    );

    let (_output, result) = run(&body);

    assert!(matches!(
        result,
        Err(PipelineError::Guardrails(report))
            if matches!(report.violations(), [GuardrailViolation::UnboundedRequestField { kind: BoundedKind::Bytes, .. }])
    ));
}

#[test]
fn the_failure_message_lists_every_violation() {
    let body = GOOD_BODY
        .replace(
            "string name = 1 [(buf.validate.field).string.max_len = 8];",
            "string name = 1; bytes data = 2;",
        )
        .replace("effect: EFFECT_CLASS_READ", "");

    let (_output, result) = run(&body);

    let message = result.unwrap_err().to_string();
    assert!(message.contains("does not declare effect"), "{message}");
    assert!(message.contains("string field name"), "{message}");
    assert!(message.contains("bytes field data"), "{message}");
}

#[test]
fn sources_that_do_not_compile_fail_the_build() {
    let (_output, result) = run("this is not protobuf");

    assert!(matches!(result, Err(PipelineError::Compile(_))));
}
