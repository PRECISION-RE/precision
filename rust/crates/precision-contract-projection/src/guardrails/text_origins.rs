use super::error::GuardrailViolation;
use super::guardrail_report::GuardrailReport;
use super::text_fields::text_fields;
use crate::descriptor::{DescriptorError, DescriptorModel, Operation, TextOrigin};

/// Checks that every string and bytes field an answer or a refusal can carry declares who wrote its text, and that
/// no field declares the product where a request can write anything into it.
///
/// Every message of the contract is examined but those only requests reach, whose text the client writes.
/// A message no method names, such as the detail of a refusal, is therefore examined too.
pub(super) fn check_text_origins(
    model: &DescriptorModel,
    operations: &[Operation],
    report: &mut GuardrailReport,
) -> Result<(), DescriptorError> {
    for text in text_fields(model, operations)? {
        let message = text.message.full_name().to_owned();
        let field = text.field.name().to_owned();
        match (text.holds_text(), text.origin) {
            (true, None) if text.answered => {
                report.push(GuardrailViolation::TextOriginNotDeclared { message, field });
            }
            (false, Some(_)) => {
                report.push(GuardrailViolation::TextOriginOnNonText { message, field });
            }
            (true, Some(origin)) if origin.is_data() && text.has_text_keys() => {
                report.push(GuardrailViolation::UnmarkedMapKeys { message, field });
            }
            (true, Some(TextOrigin::Product))
                if text.requested && text.answered && !text.is_closed(model)? =>
            {
                report.push(GuardrailViolation::ProductTextFromRequest { message, field });
            }
            _ => {}
        }
    }
    Ok(())
}
