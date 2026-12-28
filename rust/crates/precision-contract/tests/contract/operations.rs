//! The operations of the embedded contract and the registry options each declares.
//!
//! Shared operation requirements define complete method identity and public registry metadata.

use precision_contract_projection::{EffectClass, Idempotency, McpExposure};

use crate::support::{contract_model, declared_version};

use precision_fixtures::OPERATION_REQUIREMENTS as TABLE;

#[test]
fn the_contract_has_exactly_the_operations_of_the_table() {
    let mut found: Vec<String> = contract_model()
        .operations()
        .unwrap()
        .iter()
        .map(precision_contract_projection::Operation::full_name)
        .collect();
    let mut wanted: Vec<String> = TABLE.iter().map(|row| row.method.to_owned()).collect();
    found.sort();
    wanted.sort();

    assert_eq!(found, wanted);
}

#[test]
fn every_method_declares_the_options_of_its_row_when_they_are_read_back() {
    let operations = contract_model().operations().unwrap();

    for row in TABLE {
        let operation = operations
            .iter()
            .find(|operation| operation.full_name() == row.method)
            .unwrap_or_else(|| panic!("{} is not in the contract", row.method));
        let options = operation
            .options()
            .unwrap_or_else(|| panic!("{} carries no registry options", row.method));

        assert_eq!(options.cli_name(), row.cli_name, "{}", row.method);
        assert_eq!(options.effect(), row.effect, "{}", row.method);
        assert_eq!(options.long_running(), row.long_running, "{}", row.method);
        assert_eq!(operation.idempotency(), row.idempotency, "{}", row.method);
    }
}

#[test]
fn every_operation_is_a_unary_call_offered_as_an_mcp_tool() {
    for operation in contract_model().operations().unwrap() {
        assert!(!operation.client_streaming(), "{}", operation.full_name());
        assert!(!operation.server_streaming(), "{}", operation.full_name());
        assert_eq!(
            operation.options().unwrap().mcp(),
            McpExposure::Tool,
            "{}",
            operation.full_name()
        );
    }
}

#[test]
fn every_read_operation_declares_no_side_effect() {
    for operation in contract_model().operations().unwrap() {
        if operation.options().unwrap().effect() == EffectClass::Read {
            assert_eq!(
                operation.idempotency(),
                Idempotency::NoSideEffects,
                "{}",
                operation.full_name()
            );
        }
    }
}

#[test]
fn the_contract_declares_its_version() {
    let version = contract_model().contract_version().unwrap();

    assert_eq!(
        version,
        Some(declared_version().parse::<semver::Version>().unwrap())
    );
}

#[test]
fn the_requests_and_responses_of_the_operations_are_messages_of_the_contract() {
    let model = contract_model();

    for operation in model.operations().unwrap() {
        assert!(
            model.message(operation.input()).is_some(),
            "{}",
            operation.input()
        );
        assert!(
            model.message(operation.output()).is_some(),
            "{}",
            operation.output()
        );
    }
}
