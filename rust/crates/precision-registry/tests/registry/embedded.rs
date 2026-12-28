//! The registry of the embedded contract: the operations the daemon serves, found by every name a surface uses.
//!
//! Shared operation requirements define complete method identity and public registry metadata.

use precision_contract_projection::{EffectClass, Idempotency, McpExposure};
use precision_registry::OperationRegistry;

use precision_fixtures::OPERATION_REQUIREMENTS as TABLE;

fn registry() -> OperationRegistry {
    OperationRegistry::embedded().unwrap()
}

#[test]
fn the_registry_holds_exactly_the_operations_of_the_table() {
    let registry = registry();
    let mut found: Vec<String> = registry
        .operations()
        .iter()
        .map(precision_registry::RegisteredOperation::path)
        .collect();
    let mut wanted: Vec<String> = TABLE.iter().map(|row| row.path.to_owned()).collect();
    found.sort();
    wanted.sort();

    assert_eq!(found, wanted);
    assert_eq!(registry.len(), TABLE.len());
    assert!(!registry.is_empty());
}

#[test]
fn every_row_is_found_by_its_command_line_name_with_its_path_and_metadata() {
    let registry = registry();

    for row in TABLE {
        let operation = registry
            .by_cli_name(row.cli_name)
            .unwrap_or_else(|| panic!("{} has no operation", row.cli_name));

        assert_eq!(operation.path(), row.path, "{}", row.cli_name);
        assert_eq!(operation.effect(), row.effect, "{}", row.cli_name);
        assert_eq!(
            operation.long_running(),
            row.long_running,
            "{}",
            row.cli_name
        );
    }
}

#[test]
fn every_operation_is_found_by_its_path_and_its_full_name_as_the_same_operation() {
    let registry = registry();

    for row in TABLE {
        let by_path = registry.by_path(row.path).unwrap();
        let by_full_name = registry.by_full_name(&by_path.full_name()).unwrap();
        let by_cli_name = registry.by_cli_name(row.cli_name).unwrap();

        assert_eq!(by_path, by_full_name, "{}", row.path);
        assert_eq!(by_path, by_cli_name, "{}", row.path);
        assert_eq!(by_path.full_name(), row.path[1..].replacen('/', ".", 1));
    }
}

#[test]
fn a_name_the_contract_does_not_declare_finds_no_operation() {
    let registry = registry();

    assert!(registry.by_cli_name("nothing").is_none());
    assert!(registry.by_cli_name("").is_none());
    assert!(
        registry
            .by_path("/precision.project.v1.ProjectService/Nothing")
            .is_none()
    );
    assert!(
        registry
            .by_full_name("precision.project.v1.ProjectService")
            .is_none()
    );
}

#[test]
fn the_effect_filter_returns_the_operations_of_that_class_only() {
    let registry = registry();

    let reads: Vec<&str> = registry
        .with_effect(EffectClass::Read)
        .map(precision_registry::RegisteredOperation::cli_name)
        .collect();
    let expected_reads = TABLE
        .iter()
        .filter(|row| row.effect == EffectClass::Read)
        .count();

    assert_eq!(reads.len(), expected_reads);
    assert!(reads.contains(&"sections"));
    assert!(!reads.contains(&"undo"));
    assert_eq!(registry.with_effect(EffectClass::Version).count(), 1);
}

#[test]
fn the_exposure_filter_returns_every_tool_and_no_resource() {
    let registry = registry();

    assert_eq!(registry.with_mcp(McpExposure::Tool).count(), TABLE.len());
    assert_eq!(registry.with_mcp(McpExposure::Resource).count(), 0);
    assert_eq!(registry.with_mcp(McpExposure::None).count(), 0);
}

#[test]
fn a_read_operation_declares_no_side_effect_and_a_write_does_not() {
    let registry = registry();

    for operation in registry.with_effect(EffectClass::Read) {
        assert_eq!(
            operation.idempotency(),
            Idempotency::NoSideEffects,
            "{}",
            operation.cli_name()
        );
    }
    assert_eq!(
        registry.by_cli_name("load").unwrap().idempotency(),
        Idempotency::Idempotent
    );
    assert_eq!(
        registry
            .by_cli_name("rename-function")
            .unwrap()
            .idempotency(),
        Idempotency::Unknown
    );
}

#[test]
fn every_operation_names_a_request_and_a_response_of_its_own_package() {
    let registry = registry();

    for operation in registry.operations() {
        let package = operation.service().rsplit_once('.').unwrap().0;
        assert!(
            operation.request().starts_with(package),
            "{}",
            operation.cli_name()
        );
        assert!(
            operation.response().starts_with(package),
            "{}",
            operation.cli_name()
        );
    }
}

#[test]
fn an_operation_documented_in_the_contract_carries_its_comment_as_summary() {
    let registry = registry();

    let documented = registry
        .operations()
        .iter()
        .filter(|operation| {
            operation
                .summary()
                .is_some_and(|text| !text.trim().is_empty())
        })
        .count();

    assert_eq!(documented, registry.len());
}
