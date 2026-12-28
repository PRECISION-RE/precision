use std::time::Duration;

use crate::identity::PassIdentity;

/// The result of a pass run that completed within its budget.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PassReport<T> {
    identity: PassIdentity,
    output: T,
    elapsed: Duration,
}

#[bon::bon]
impl<T> PassReport<T> {
    /// Accepted output and elapsed duration of one identified invocation.
    #[builder]
    pub(super) fn new(identity: PassIdentity, output: T, elapsed: Duration) -> Self {
        Self {
            identity,
            output,
            elapsed,
        }
    }

    /// The pass that ran.
    #[must_use]
    pub const fn identity(&self) -> &PassIdentity {
        &self.identity
    }

    /// What the pass produced.
    #[must_use]
    pub const fn output(&self) -> &T {
        &self.output
    }

    /// What the pass produced, by value.
    #[must_use]
    pub fn into_output(self) -> T {
        self.output
    }

    /// The time the run took.
    #[must_use]
    pub const fn elapsed(&self) -> Duration {
        self.elapsed
    }
}
