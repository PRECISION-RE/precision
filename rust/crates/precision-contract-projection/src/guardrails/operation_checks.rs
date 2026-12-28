use std::collections::BTreeMap;

use super::constants::{CLI_NAME_OPTION, EFFECT_OPTION, MCP_OPTION};
use super::error::GuardrailViolation;
use super::guardrail_report::GuardrailReport;
use crate::descriptor::{EffectClass, Idempotency, McpExposure, Operation};

/// Checks the registry options of every operation: present, complete, with distinct kebab-case command line names,
/// and coherent with the idempotency the method declares.
pub(super) fn check_operations(operations: &[Operation], report: &mut GuardrailReport) {
    let mut by_cli_name: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for operation in operations {
        let method = operation.full_name();
        let Some(options) = operation.options() else {
            report.push(GuardrailViolation::MethodWithoutOptions { method });
            continue;
        };
        if options.effect() == EffectClass::Unspecified {
            report.push(GuardrailViolation::OptionNotDeclared {
                method: method.clone(),
                option: EFFECT_OPTION,
            });
        }
        if options.mcp() == McpExposure::Unspecified {
            report.push(GuardrailViolation::OptionNotDeclared {
                method: method.clone(),
                option: MCP_OPTION,
            });
        }
        if options.cli_name().is_empty() {
            report.push(GuardrailViolation::OptionNotDeclared {
                method: method.clone(),
                option: CLI_NAME_OPTION,
            });
        } else if !is_kebab_case(options.cli_name()) {
            report.push(GuardrailViolation::CliNameNotKebabCase {
                method: method.clone(),
                name: options.cli_name().to_owned(),
            });
        } else {
            by_cli_name
                .entry(options.cli_name())
                .or_default()
                .push(method.clone());
        }
        if options.effect() == EffectClass::Read
            && operation.idempotency() != Idempotency::NoSideEffects
        {
            report.push(GuardrailViolation::ReadWithSideEffects {
                method,
                idempotency: operation.idempotency(),
            });
        }
    }
    for (name, methods) in by_cli_name {
        if methods.len() > 1 {
            report.push(GuardrailViolation::CliNameShared {
                name: name.to_owned(),
                methods,
            });
        }
    }
}

/// Whether `name` is lowercase words of letters and digits joined by single hyphens, starting with a letter.
fn is_kebab_case(name: &str) -> bool {
    let mut characters = name.chars();
    let starts_with_letter = characters
        .next()
        .is_some_and(|first| first.is_ascii_lowercase());
    starts_with_letter
        && name.chars().all(|character| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
        })
        && !name.contains("--")
        && !name.ends_with('-')
}
