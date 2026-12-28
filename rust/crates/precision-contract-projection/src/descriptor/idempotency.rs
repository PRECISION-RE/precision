use std::fmt;

use buffa_descriptor::generated::descriptor::method_options::IdempotencyLevel;

/// Idempotency of an operation, from the standard `idempotency_level` option of its method.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Idempotency {
    /// Not declared.
    Unknown,
    /// The operation has no side effect.
    NoSideEffects,
    /// Repeating the operation has the effect of doing it once.
    Idempotent,
}

impl Idempotency {
    /// The idempotency the standard option `level` declares.
    #[must_use]
    pub const fn of(level: Option<IdempotencyLevel>) -> Self {
        match level {
            Some(IdempotencyLevel::NO_SIDE_EFFECTS) => Self::NoSideEffects,
            Some(IdempotencyLevel::IDEMPOTENT) => Self::Idempotent,
            Some(IdempotencyLevel::IDEMPOTENCY_UNKNOWN) | None => Self::Unknown,
        }
    }

    /// Kebab-case name of the idempotency.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::NoSideEffects => "no-side-effects",
            Self::Idempotent => "idempotent",
        }
    }
}

impl fmt::Display for Idempotency {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}
