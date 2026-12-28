use std::collections::BTreeMap;

use super::compatibility_report::CompatibilityReport;
use super::constants::CONTRACT_PACKAGE_PREFIX;
use super::incompatibility::Incompatibility;
use crate::descriptor::{DescriptorError, DescriptorModel, Operation, OperationOptions};

/// Compares every service and method of the contract in `before` with its namesake in `after`, the registry
/// options of the methods included.
pub(super) fn check_services(
    before: &DescriptorModel,
    after: &DescriptorModel,
    report: &mut CompatibilityReport,
) -> Result<(), DescriptorError> {
    let after_operations: BTreeMap<String, Operation> = after
        .operations()?
        .into_iter()
        .map(|operation| (operation.full_name(), operation))
        .collect();
    let before_operations = before.operations()?;
    for service in before.pool().services() {
        if !service.full_name().starts_with(CONTRACT_PACKAGE_PREFIX) {
            continue;
        }
        if after.pool().service_by_name(service.full_name()).is_none() {
            report.push(Incompatibility::ServiceRemoved {
                service: service.full_name().to_owned(),
            });
        }
    }
    for operation in &before_operations {
        if !operation.service().starts_with(CONTRACT_PACKAGE_PREFIX) {
            continue;
        }
        let method = operation.full_name();
        let Some(counterpart) = after_operations.get(&method) else {
            if after.pool().service_by_name(operation.service()).is_some() {
                report.push(Incompatibility::MethodRemoved { method });
            }
            continue;
        };
        check_method(operation, counterpart, report);
    }
    Ok(())
}

fn check_method(before: &Operation, after: &Operation, report: &mut CompatibilityReport) {
    let method = before.full_name();
    for (side, earlier, later) in [
        ("request", before.input(), after.input()),
        ("response", before.output(), after.output()),
    ] {
        if earlier != later {
            report.push(Incompatibility::MethodTypeChanged {
                method: method.clone(),
                side,
                before: earlier.to_owned(),
                after: later.to_owned(),
            });
        }
    }
    if before.client_streaming() != after.client_streaming()
        || before.server_streaming() != after.server_streaming()
    {
        report.push(Incompatibility::MethodStreamingChanged {
            method: method.clone(),
        });
    }
    if before.idempotency() != after.idempotency() {
        report.push(option_changed(
            &method,
            "idempotency",
            before.idempotency().to_string(),
            after.idempotency().to_string(),
        ));
    }
    match (before.options(), after.options()) {
        (Some(_), None) => report.push(Incompatibility::OperationOptionsRemoved { method }),
        (Some(earlier), Some(later)) => check_options(&method, earlier, later, report),
        (None, _) => {}
    }
}

fn check_options(
    method: &str,
    before: &OperationOptions,
    after: &OperationOptions,
    report: &mut CompatibilityReport,
) {
    if before.effect() != after.effect() {
        report.push(option_changed(
            method,
            "effect",
            before.effect().to_string(),
            after.effect().to_string(),
        ));
    }
    if before.cli_name() != after.cli_name() {
        report.push(option_changed(
            method,
            "cli_name",
            before.cli_name().to_owned(),
            after.cli_name().to_owned(),
        ));
    }
    if before.mcp() != after.mcp() {
        report.push(option_changed(
            method,
            "mcp",
            before.mcp().to_string(),
            after.mcp().to_string(),
        ));
    }
    if before.long_running() != after.long_running() {
        report.push(option_changed(
            method,
            "long_running",
            before.long_running().to_string(),
            after.long_running().to_string(),
        ));
    }
}

fn option_changed(
    method: &str,
    option: &'static str,
    before: String,
    after: String,
) -> Incompatibility {
    Incompatibility::OperationOptionChanged {
        method: method.to_owned(),
        option,
        before,
        after,
    }
}
