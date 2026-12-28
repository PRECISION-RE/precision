/// How a validation rule reaches the published JSON Schema of an operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RuleStatus {
    /// The schema carries the rule exactly: an input the schema accepts satisfies the rule, and one it refuses
    /// breaks it.
    Exact,
    /// The server enforces the rule and the schema only describes it, because no keyword of JSON Schema 2020-12
    /// expresses it exactly.
    ServerEnforced,
}

impl RuleStatus {
    /// Kebab-case name of the status.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::ServerEnforced => "server-enforced",
        }
    }
}
