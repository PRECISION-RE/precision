//! The request an invocation makes: `ProtoJSON`, with the 64-bit values as decimal strings.

use serde_json::{Value, json};

use crate::support::{invocation, try_invocation};

const INPUT: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn body(arguments: &[&str]) -> Value {
    serde_json::from_str(invocation(arguments).body()).unwrap()
}

#[test]
fn a_single_page_is_an_output_choice_and_keeps_the_wire_request_and_offer() {
    let common = ["list-functions", "--input", INPUT, "--page-size", "2"];
    let walk = invocation(&common);
    let first = invocation(&[&common[..], &["--single-page"]].concat());
    assert!(walk.paged() && !walk.single_page());
    assert!(first.paged() && first.single_page());
    assert_eq!(walk.body(), first.body());
    assert_eq!(walk.response_budget(), first.response_budget());
    let resumed =
        invocation(&[&common[..], &["--single-page", "--page-token", "position"]].concat());
    assert_eq!(
        serde_json::from_str::<Value>(resumed.body()).unwrap()["pageToken"],
        "position"
    );
    assert!(try_invocation(&["status", "--single-page"]).is_err());
}

#[test]
fn an_unpaged_response_offer_keeps_absence_zero_and_full_width_through_actual_cli_projection() {
    use precision_command_line::CommandTree;
    use precision_contract_projection::{CliModel, DescriptorModel, SourceInfo, SourceSet};
    let source = r#"
syntax = "proto3";
package fixture.v1;
import "precision/registry/v1/registry.proto";
message Request { optional uint64 max_response_bytes = 1 [json_name = "replyCapacity"]; }
message Response {}
service BudgetService {
  rpc Run(Request) returns (Response) {
    option idempotency_level = NO_SIDE_EFFECTS;
    option (precision.registry.v1.operation) = {
      effect: EFFECT_CLASS_READ
      cli_name: "budget-probe"
      mcp: MCP_EXPOSURE_TOOL
    };
  }
}
"#;
    let contract_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../proto");
    let compiled = SourceSet::new()
        .with_directory(contract_root)
        .with_virtual_file("fixture/v1/budget.proto", source)
        .compile(&["fixture/v1/budget.proto"], SourceInfo::Keep)
        .unwrap();
    let descriptor = DescriptorModel::from_bytes(compiled.bytes()).unwrap();
    let tree = CommandTree::new(CliModel::of(&descriptor).unwrap());
    for offered in [None, Some("0"), Some("18446744073709551615")] {
        let mut arguments = vec!["precision", "budget-probe"];
        if let Some(value) = offered {
            arguments.extend(["--max-response-bytes", value]);
        }
        let matches = crate::support::root(&tree)
            .try_get_matches_from(arguments)
            .unwrap();
        let (name, values) = matches.subcommand().unwrap();
        let invocation = tree.invocation(name, values).unwrap();
        assert!(!invocation.paged());
        let field = invocation.response_budget().unwrap();
        assert_eq!(field.proto_name(), "max_response_bytes");
        assert_eq!(field.json_name(), "replyCapacity");
        let actual: Value = serde_json::from_str(invocation.body()).unwrap();
        assert_eq!(
            actual,
            offered.map_or_else(|| json!({}), |value| json!({"replyCapacity": value}))
        );
    }
}

#[test]
fn a_command_calls_the_method_of_its_operation() {
    let load = invocation(&["load", "--path", "C:/fixtures/sample.exe"]);

    assert_eq!(load.command(), "load");
    assert_eq!(
        load.path(),
        "/precision.analysis.v1.AnalysisService/LoadInput"
    );
    assert_eq!(load.body(), r#"{"path":"C:/fixtures/sample.exe"}"#);
}

#[test]
fn a_message_argument_is_an_object_of_its_fields_with_the_address_as_a_decimal_string() {
    let request = body(&[
        "rename-function",
        "--element-input",
        INPUT,
        "--element-stage",
        "runtime-image",
        "--element-address",
        "4198400",
        "--new-name",
        "entry",
    ]);

    assert_eq!(
        request,
        json!({
            "element": {
                "input": INPUT,
                "stage": "IMAGE_STAGE_RUNTIME_IMAGE",
                "address": "4198400"
            },
            "newName": "entry"
        })
    );
}

#[test]
fn an_address_in_hexadecimal_is_the_same_request_as_in_decimal() {
    let hexadecimal = body(&[
        "comment-address",
        "--element-input",
        INPUT,
        "--element-stage",
        "file-image",
        "--element-address",
        "0x401000",
        "--text",
        "note",
    ]);
    let decimal = body(&[
        "comment-address",
        "--element-input",
        INPUT,
        "--element-stage",
        "file-image",
        "--element-address",
        "4198400",
        "--text",
        "note",
    ]);

    assert_eq!(hexadecimal, decimal);
    assert_eq!(hexadecimal["element"]["address"], json!("4198400"));
}

#[test]
fn an_optional_argument_that_is_not_given_is_absent_and_one_that_is_given_is_present() {
    assert_eq!(body(&["undo"]), json!({}));
    assert_eq!(
        body(&["undo", "--sequence", "3"]),
        json!({ "sequence": "3" })
    );
    assert_eq!(body(&["conflicts"]), json!({}));
    assert_eq!(
        body(&["conflicts", "--input", INPUT]),
        json!({ "input": INPUT })
    );
}

#[test]
fn recursive_entries_accept_repeated_hexadecimal_addresses() {
    assert_eq!(
        body(&[
            "analyze-static",
            "--input",
            INPUT,
            "--entry-points",
            "0x00401000",
            "--entry-points",
            "4198416",
            "--minimum-string-characters",
            "6",
        ]),
        json!({
            "input": INPUT,
            "entryPoints": ["4198400", "4198416"],
            "minimumStringCharacters": 6,
        })
    );
}

#[test]
fn a_command_with_no_field_makes_an_empty_request() {
    assert_eq!(body(&["status"]), json!({}));
    assert_eq!(body(&["checkpoint"]), json!({}));
}

#[test]
fn a_value_an_argument_cannot_take_is_refused_with_the_argument_and_the_value() {
    let error = try_invocation(&[
        "rename-function",
        "--element-input",
        INPUT,
        "--element-stage",
        "runtime-image",
        "--element-address",
        "not-a-number",
        "--new-name",
        "entry",
    ])
    .unwrap_err();

    assert!(error.contains("element-address"), "{error}");
    assert!(error.contains("not-a-number"), "{error}");
}

#[test]
fn a_value_outside_an_enumeration_is_refused_by_the_parser() {
    let error = try_invocation(&[
        "rename-function",
        "--element-stage",
        "somewhere",
        "--element-input",
        INPUT,
    ])
    .unwrap_err();

    assert!(error.contains("somewhere"), "{error}");
}

#[test]
fn negative_numbers_reach_the_field_parser_without_swallowing_options() {
    let signed = body(&["list-functions", "--input", INPUT, "--page-size", "-1"]);
    assert_eq!(signed["pageSize"], -1);
    let message = try_invocation(&[
        "rename-function",
        "--element-input",
        INPUT,
        "--element-stage",
        "runtime-image",
        "--element-address",
        "-1",
        "--new-name",
        "entry",
    ])
    .unwrap_err();
    assert!(
        message.contains("element-address") && message.contains("unsigned"),
        "{message}"
    );
    assert!(message.contains("-1"), "{message}");
    assert!(try_invocation(&["list-functions", "--page-size", "--single-page"]).is_err());
}

#[test]
fn a_number_above_the_range_of_its_kind_is_refused() {
    let error = try_invocation(&[
        "rename-function",
        "--element-input",
        INPUT,
        "--element-stage",
        "runtime-image",
        "--element-address",
        "18446744073709551616",
        "--new-name",
        "entry",
    ])
    .unwrap_err();

    assert!(error.contains("element-address"), "{error}");
}

#[test]
fn an_unknown_command_is_refused() {
    assert!(try_invocation(&["not-a-command"]).is_err());
}
