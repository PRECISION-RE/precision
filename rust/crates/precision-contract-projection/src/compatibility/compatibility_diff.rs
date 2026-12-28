use super::compatibility_report::CompatibilityReport;
use super::enum_changes::check_enums;
use super::message_changes::check_messages;
use super::service_changes::check_services;
use crate::descriptor::{DescriptorError, DescriptorModel};

/// The comparison of a contract with the last released version of it.
///
/// It covers the field numbers and the reservations of the messages and enums, the shape of every method, the
/// registry options of every method and the validation rules of every field, so a change that leaves the wire
/// format intact but alters a command name, a tool exposure or the inputs a rule accepts is reported too.
#[derive(Debug, Clone, Copy)]
pub struct CompatibilityDiff;

impl CompatibilityDiff {
    /// Compares `current` with `baseline`, the last released contract, and reports every incompatibility.
    ///
    /// Only the packages of the contract are compared; additions are compatible and are not reported. A rule
    /// that became stricter is reported whichever message carries it.
    ///
    /// # Errors
    ///
    /// [`DescriptorError`] when the options of an element of either contract cannot be read.
    pub fn between(
        baseline: &DescriptorModel,
        current: &DescriptorModel,
    ) -> Result<CompatibilityReport, DescriptorError> {
        let mut report = CompatibilityReport::default();
        check_messages(baseline, current, &mut report)?;
        check_enums(baseline, current, &mut report);
        check_services(baseline, current, &mut report)?;
        Ok(report)
    }
}
