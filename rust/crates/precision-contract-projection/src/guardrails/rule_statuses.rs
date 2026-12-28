use super::error::GuardrailViolation;
use super::guardrail_report::GuardrailReport;
use crate::descriptor::{DescriptorError, DescriptorModel};
use crate::rules::RuleCatalog;

/// Checks that every validation rule the contract sets has a projection status in the catalog.
pub(super) fn check_rule_statuses(
    model: &DescriptorModel,
    report: &mut GuardrailReport,
) -> Result<(), DescriptorError> {
    for message in model.pool().messages() {
        for field in message.fields() {
            let element = format!("{}.{}", message.full_name(), field.name());
            for entry in model.field_rules(field, &element)? {
                if RuleCatalog::status_of(entry.group(), entry.rule()).is_none() {
                    report.push(GuardrailViolation::RuleWithoutStatus {
                        message: message.full_name().to_owned(),
                        field: field.name().to_owned(),
                        rule: entry.qualified_name(),
                    });
                }
            }
        }
    }
    Ok(())
}
