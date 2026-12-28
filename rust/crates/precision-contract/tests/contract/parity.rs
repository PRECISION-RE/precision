//! Every operation has the same input and output schema in the descriptor set and in the command line model.
//!
//! The MCP tool list joins them once the MCP adapter exists; it takes its schemas from the same projection.

use precision_contract_projection::{CliModel, SchemaProjector};
use serde_json::Value;

use crate::support::contract_model;

#[test]
fn every_operation_is_a_command_with_the_schemas_the_projection_gives_its_messages() {
    let model = contract_model();
    let cli = CliModel::of(&model).unwrap();
    let projector = SchemaProjector::new(&model);

    for operation in model.operations().unwrap() {
        let cli_name = operation.options().unwrap().cli_name();
        let command = cli
            .command(cli_name)
            .unwrap_or_else(|| panic!("{cli_name} is no command"));

        assert_eq!(command.operation(), operation.full_name());
        assert_eq!(
            command.input_schema(),
            &projector.message_schema(operation.input()).unwrap(),
            "{cli_name} input"
        );
        assert_eq!(
            command.output_schema(),
            &projector.message_schema(operation.output()).unwrap(),
            "{cli_name} output"
        );
    }
}

#[test]
fn the_commands_and_the_operations_are_one_to_one() {
    let model = contract_model();
    let cli = CliModel::of(&model).unwrap();

    assert_eq!(cli.commands().len(), model.operations().unwrap().len());
}

#[test]
fn every_schema_is_a_valid_2020_12_object_schema() {
    let model = contract_model();
    let cli = CliModel::of(&model).unwrap();

    for command in cli.commands() {
        for (side, schema) in [
            ("input", command.input_schema()),
            ("output", command.output_schema()),
        ] {
            assert_eq!(schema["type"], "object", "{} {side}", command.name());
            assert_eq!(
                schema["$schema"],
                "https://json-schema.org/draft/2020-12/schema",
                "{} {side}",
                command.name()
            );
            jsonschema::draft202012::new(schema)
                .unwrap_or_else(|error| panic!("{} {side}: {error}", command.name()));
        }
    }
}

#[test]
fn a_command_has_one_argument_per_field_of_its_request() {
    let model = contract_model();
    let cli = CliModel::of(&model).unwrap();

    for operation in model.operations().unwrap() {
        let command = cli
            .command(operation.options().unwrap().cli_name())
            .unwrap();
        let fields = model.message(operation.input()).unwrap().fields().len();

        assert_eq!(command.arguments().len(), fields, "{}", command.name());
    }
}

#[test]
fn the_input_schema_of_a_request_that_holds_a_digest_requires_it() {
    let model = contract_model();
    let cli = CliModel::of(&model).unwrap();

    let schema: &Value = cli.command("sections").unwrap().input_schema();

    assert_eq!(schema["required"], serde_json::json!(["input"]));
    assert_eq!(schema["properties"]["input"]["minLength"], 64);
    assert_eq!(schema["properties"]["input"]["maxLength"], 64);
    assert_eq!(
        schema["properties"]["input"]["x-server-enforced"],
        serde_json::json!(["string.pattern = \"^[0-9a-f]{64}$\""])
    );
}
