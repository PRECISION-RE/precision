/// Result of a gate that ran: whether it passed and the report to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateOutcome {
    passed: bool,
    report: String,
}

impl GateOutcome {
    /// Outcome with the given verdict and report text.
    #[must_use]
    pub const fn new(passed: bool, report: String) -> Self {
        Self { passed, report }
    }

    /// Whether the gate passed.
    #[must_use]
    pub const fn passed(&self) -> bool {
        self.passed
    }

    /// Report to show to the person running the gate.
    #[must_use]
    pub fn report(&self) -> &str {
        &self.report
    }
}
