use std::collections::BTreeSet;

use super::capability::Capability;

/// The capabilities an implementation of version control declares.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Capabilities(BTreeSet<Capability>);

impl Capabilities {
    /// The set of `capabilities`.
    #[must_use]
    pub fn new(capabilities: impl IntoIterator<Item = Capability>) -> Self {
        Self(capabilities.into_iter().collect())
    }

    /// Whether the implementation declares `capability`.
    #[must_use]
    pub fn has(&self, capability: Capability) -> bool {
        self.0.contains(&capability)
    }

    /// The declared capabilities, in order.
    pub fn iter(&self) -> impl Iterator<Item = Capability> + '_ {
        self.0.iter().copied()
    }
}

#[cfg(test)]
mod tests {
    use super::{Capabilities, Capability};

    #[test]
    fn a_capability_is_declared_only_when_it_was_given() {
        let capabilities = Capabilities::new([Capability::Commit, Capability::Hooks]);
        assert!(capabilities.has(Capability::Commit));
        assert!(!capabilities.has(Capability::Push));
        assert_eq!(
            capabilities.iter().collect::<Vec<_>>(),
            [Capability::Commit, Capability::Hooks]
        );
    }
}
