use super::{ProviderDescriptor, UncachedReason};

/// Eligibility for reuse across invocations with immutable provider semantics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderReproducibility {
    /// Complete provider-owned attestation for the actual retained implementation.
    Attested(ProviderDescriptor),
    /// Analysis remains available while persisted reuse is refused.
    Uncached(UncachedReason),
}

impl Default for ProviderReproducibility {
    fn default() -> Self {
        Self::Uncached(UncachedReason::UnknownProvider)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_default_provider_has_no_implicit_implementation_attestation() {
        assert_eq!(
            ProviderReproducibility::default(),
            ProviderReproducibility::Uncached(UncachedReason::UnknownProvider)
        );
    }
}
