use super::error::GuardrailViolation;
use super::guardrail_report::GuardrailReport;
use super::operation_checks::check_operations;
use super::package_imports::check_package_imports;
use super::request_bounds::check_request_bounds;
use super::rule_statuses::check_rule_statuses;
use super::text_fields::text_fields;
use super::text_origins::check_text_origins;
use crate::descriptor::{DescriptorError, DescriptorModel, TextOrigin};

/// The guardrails a contract must satisfy for the build to accept it.
#[derive(Debug, Clone, Copy)]
pub struct GuardrailChecker;

impl GuardrailChecker {
    /// Checks `model` against every guardrail and reports every violation, not only the first.
    ///
    /// # Errors
    ///
    /// [`DescriptorError`] when an imported file is absent or an element's options cannot be read.
    /// A contract that breaks a guardrail produces a report with violations.
    pub fn check(model: &DescriptorModel) -> Result<GuardrailReport, DescriptorError> {
        let mut report = GuardrailReport::default();
        check_package_imports(model, &mut report)?;
        if model.contract_version()?.is_none() {
            report.push(GuardrailViolation::ContractVersionNotDeclared);
        }
        let operations = model.operations()?;
        check_operations(&operations, &mut report);
        check_request_bounds(model, &operations, &mut report)?;
        check_rule_statuses(model, &mut report)?;
        check_text_origins(model, &operations, &mut report)?;
        Ok(report)
    }

    /// Every text of an answer or of a refusal declared the product's that no pattern or closed list fixes, as
    /// `message.field`, in declaration order.
    ///
    /// The word of the product on these rests on how each is written, so each one is reviewed against its reason.
    ///
    /// # Errors
    ///
    /// The errors of [`check`](Self::check).
    pub fn open_product_texts(model: &DescriptorModel) -> Result<Vec<String>, DescriptorError> {
        let mut found = Vec::new();
        for text in text_fields(model, &model.operations()?)? {
            if text.answered
                && text.holds_text()
                && text.origin == Some(TextOrigin::Product)
                && !text.is_closed(model)?
            {
                found.push(text.element());
            }
        }
        Ok(found)
    }
}
