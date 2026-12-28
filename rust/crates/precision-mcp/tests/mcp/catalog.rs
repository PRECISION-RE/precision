//! The tool list: one tool per exposed operation, the same schemas as the contract and the command line model, and
//! the hints the effect classes give.

use precision_contract_projection::{CliModel, EffectClass, McpExposure, SchemaProjector};
use precision_mcp::TextMarks;
use precision_registry::RegisteredOperation;
use rmcp::model::Tool;
use serde_json::Value;

use crate::support::{Harness, catalog, model, registry};

/// The output schema a tool publishes for the schema the contract projects: each marked value as its object.
fn published(schema: &Value) -> Value {
    TextMarks::of(schema.clone()).published()
}

fn is_valid_tool_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

#[tokio::test]
async fn the_client_lists_one_tool_per_exposed_operation_in_registry_order() {
    let harness = Harness::new().await;
    let registry = registry();

    let listed = harness.client.list_all_tools().await.unwrap();

    let expected: Vec<&str> = registry
        .with_mcp(McpExposure::Tool)
        .map(RegisteredOperation::cli_name)
        .collect();
    let names: Vec<&str> = listed.iter().map(|tool| &*tool.name).collect();
    assert_eq!(names, expected);
    assert_ne!(names.len(), 0);
}

#[test]
fn a_tool_is_named_as_the_command_line_names_its_operation_with_the_characters_mcp_allows() {
    for entry in catalog().entries() {
        assert_eq!(entry.tool().name, entry.operation().cli_name());
        assert!(
            is_valid_tool_name(&entry.tool().name),
            "{}",
            entry.tool().name
        );
    }
}

#[test]
fn namespace_source_tools_keep_the_cli_names_and_expose_role_and_availability() {
    let model = model();
    let cli = CliModel::of(&model).unwrap();
    let catalog = catalog();
    for (name, method) in [
        (
            "list-native-namespace-claims",
            "ListNativeNamespaceClaimsFromSource",
        ),
        (
            "list-native-namespace-evidence",
            "ListNativeNamespaceEvidenceFromSource",
        ),
    ] {
        let entry = catalog.find(name).unwrap();
        assert_eq!(entry.operation().method(), method);
        assert_eq!(entry.operation().effect(), EffectClass::Read);
        assert_eq!(entry.tool().name, name);
        let input = Value::Object((*entry.tool().input_schema).clone());
        let output = Value::Object((**entry.tool().output_schema.as_ref().unwrap()).clone());
        assert!(input["properties"]["source"].is_object());
        assert!(output["properties"]["source"].is_object());
        assert!(output["properties"]["availability"].is_object());
        let command = cli.command(name).unwrap();
        assert_eq!(command.input_schema(), &input);
        assert_eq!(&published(command.output_schema()), &output);
    }
}

#[test]
fn every_operation_has_the_same_input_and_output_schema_in_the_descriptor_set_the_tool_list_and_the_cli_model()
 {
    let model = model();
    let projector = SchemaProjector::new(&model);
    let cli = CliModel::of(&model).unwrap();
    let registry = registry();
    let catalog = catalog();

    for operation in registry.operations() {
        let from_descriptors = (
            projector.message_schema(operation.request()).unwrap(),
            projector.message_schema(operation.response()).unwrap(),
        );
        let command = cli.command(operation.cli_name()).unwrap();
        assert_eq!(
            (
                command.input_schema().clone(),
                command.output_schema().clone()
            ),
            from_descriptors,
            "the command line model of {}",
            operation.cli_name()
        );
        let tool: &Tool = catalog.find(operation.cli_name()).unwrap().tool();
        assert_eq!(
            Value::Object((*tool.input_schema).clone()),
            from_descriptors.0,
            "the input schema of the tool {}",
            operation.cli_name()
        );
        assert_eq!(
            Value::Object((**tool.output_schema.as_ref().unwrap()).clone()),
            published(&from_descriptors.1),
            "the output schema of the tool {}",
            operation.cli_name()
        );
    }
}

#[test]
fn the_description_of_each_query_says_that_the_analysis_comes_first_with_its_summary_view() {
    let catalog = catalog();

    for name in [
        "list-functions",
        "search-strings",
        "references-to",
        "references-from",
        "containing-function",
        "disassemble-function",
        "disassemble-range",
    ] {
        let entry = catalog
            .entries()
            .iter()
            .find(|entry| entry.tool().name == name)
            .unwrap();
        let description = entry.tool().description.as_deref().unwrap();
        assert!(
            description.contains("analyze-static") && description.contains("summary view"),
            "{name}: {description}"
        );
    }
}

#[test]
fn the_tools_are_exactly_the_operations_of_the_registry_and_of_the_command_line_model() {
    let cli = CliModel::of(&model()).unwrap();
    let catalog = catalog();

    let mut tools: Vec<String> = catalog
        .entries()
        .iter()
        .map(|entry| entry.tool().name.to_string())
        .collect();
    let mut commands: Vec<String> = cli
        .commands()
        .iter()
        .map(|command| command.name().to_owned())
        .collect();
    tools.sort();
    commands.sort();

    assert_eq!(tools, commands);
}

#[test]
fn the_hints_follow_the_effect_class_of_the_operation() {
    for entry in catalog().entries() {
        let annotations = entry.tool().annotations.as_ref().unwrap();
        let name = &entry.tool().name;
        assert_eq!(annotations.open_world_hint, Some(false), "{name}");
        match entry.operation().effect() {
            EffectClass::Read if name == "analyze-static" => {
                assert_eq!(annotations.read_only_hint, Some(false), "{name}");
                assert_eq!(annotations.destructive_hint, Some(false), "{name}");
                assert_eq!(annotations.idempotent_hint, Some(true), "{name}");
                let description = entry.tool().description.as_deref().unwrap();
                assert!(description.contains("project cache"));
                assert!(description.contains("already recorded in the journal"));
                assert!(description.contains("adds no journal entry"));
            }
            EffectClass::Read => {
                assert_eq!(annotations.read_only_hint, Some(true), "{name}");
            }
            EffectClass::Revert | EffectClass::Discard => {
                assert_eq!(annotations.read_only_hint, Some(false), "{name}");
                assert_eq!(annotations.destructive_hint, Some(true), "{name}");
            }
            EffectClass::Write | EffectClass::Version | EffectClass::Control => {
                assert_eq!(annotations.read_only_hint, Some(false), "{name}");
                assert_eq!(annotations.destructive_hint, Some(false), "{name}");
            }
            EffectClass::Unspecified => panic!("{name} declares no effect class"),
        }
    }
}

#[test]
fn the_read_only_tools_leave_the_project_and_its_stored_reports_unchanged() {
    let catalog = catalog();
    let read_only: Vec<&str> = catalog
        .entries()
        .iter()
        .filter(|entry| {
            entry
                .tool()
                .annotations
                .as_ref()
                .is_some_and(|annotations| annotations.read_only_hint == Some(true))
        })
        .map(|entry| entry.operation().cli_name())
        .collect();
    let reads: Vec<&str> = catalog
        .entries()
        .iter()
        .filter(|entry| entry.operation().is_read_only())
        .map(|entry| entry.operation().cli_name())
        .collect();

    assert_eq!(read_only, reads);
    assert!(read_only.contains(&"sections"));
    assert!(!read_only.contains(&"analyze-static"));
    assert!(!read_only.contains(&"rename-function"));
}

#[test]
fn the_lift_of_a_store_layout_is_marked_destructive_for_the_confirmation_of_the_host() {
    let catalog = catalog();
    let entry = catalog
        .entries()
        .iter()
        .find(|entry| entry.tool().name == "lift-store-layout")
        .expect("the lift is a tool");
    let annotations = entry.tool().annotations.as_ref().unwrap();
    assert_eq!(annotations.read_only_hint, Some(false));
    assert_eq!(
        annotations.destructive_hint,
        Some(true),
        "the lift discards the derived representation and no journal entry undoes it"
    );
}
