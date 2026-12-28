use std::fmt;

use super::incompatibility::Incompatibility;

/// The incompatibilities of a contract with the earlier version it is compared to.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CompatibilityReport {
    incompatibilities: Vec<Incompatibility>,
}

impl CompatibilityReport {
    pub(super) fn push(&mut self, incompatibility: Incompatibility) {
        self.incompatibilities.push(incompatibility);
    }

    /// Whether the contract is compatible with the earlier version.
    #[must_use]
    pub fn is_compatible(&self) -> bool {
        self.incompatibilities.is_empty()
    }

    /// The incompatibilities, in the order the comparison found them.
    #[must_use]
    pub fn incompatibilities(&self) -> &[Incompatibility] {
        &self.incompatibilities
    }
}

impl fmt::Display for CompatibilityReport {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for incompatibility in &self.incompatibilities {
            writeln!(formatter, "{incompatibility}")?;
        }
        Ok(())
    }
}
