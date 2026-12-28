use std::num::NonZeroU64;

use super::error::InvocationCountError;

/// Checked multiplicity of outstanding invocations for one pass identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvocationCount(NonZeroU64);

impl Default for InvocationCount {
    fn default() -> Self {
        Self(NonZeroU64::MIN)
    }
}

impl InvocationCount {
    /// Validates a stored outstanding count.
    ///
    /// # Errors
    ///
    /// An empty count cannot protect an outstanding invocation.
    pub fn new(count: u64) -> Result<Self, InvocationCountError> {
        NonZeroU64::new(count)
            .map(Self)
            .ok_or(InvocationCountError::Empty)
    }

    /// Number of outstanding invocations.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0.get()
    }

    /// Count after one additional invocation begins.
    ///
    /// # Errors
    ///
    /// An invocation count beyond its representable range.
    pub fn increment(self) -> Result<Self, InvocationCountError> {
        let count = self
            .get()
            .checked_add(1)
            .ok_or(InvocationCountError::Overflow {
                current: self.get(),
            })?;
        Self::new(count)
    }

    /// Remaining protection after one invocation ends.
    #[must_use]
    pub fn decrement(self) -> Option<Self> {
        NonZeroU64::new(self.get() - 1).map(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_keep_the_last_invocation_and_refuse_overflow() {
        let first = InvocationCount::default();
        assert_eq!(first.get(), 1);
        assert_eq!(first.increment().unwrap().decrement(), Some(first));
        assert_eq!(first.decrement(), None);
        assert_eq!(InvocationCount::new(0), Err(InvocationCountError::Empty));
        let maximum = InvocationCount::new(u64::MAX).unwrap();
        assert_eq!(
            maximum.increment(),
            Err(InvocationCountError::Overflow { current: u64::MAX })
        );
        assert_eq!(maximum.get(), u64::MAX);
    }
}
