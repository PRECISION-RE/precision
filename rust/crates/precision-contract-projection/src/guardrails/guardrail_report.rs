use std::fmt;

use super::error::GuardrailViolation;

/// The violations of the guardrails a contract has, in the order the checks found them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GuardrailReport {
    violations: Vec<GuardrailViolation>,
}

impl GuardrailReport {
    pub(super) fn push(&mut self, violation: GuardrailViolation) {
        self.violations.push(violation);
    }

    /// Whether the contract satisfies every guardrail.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.violations.is_empty()
    }

    /// The violations.
    #[must_use]
    pub fn violations(&self) -> &[GuardrailViolation] {
        &self.violations
    }
}

impl fmt::Display for GuardrailReport {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for violation in &self.violations {
            writeln!(formatter, "{violation}")?;
        }
        Ok(())
    }
}
