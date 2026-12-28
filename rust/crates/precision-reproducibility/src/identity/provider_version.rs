use precision_bounded_text::{BoundedText, TextKind, TextShape};

/// Text kind for a provider's exact version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProviderVersionKind {}

impl TextKind for ProviderVersionKind {
    const LABEL: &'static str = "provider implementation version";
    const MAX_BYTES: usize = super::constants::MAX_PROVIDER_VERSION_BYTES;
    const SHAPE: TextShape = TextShape::SingleLine;
}

/// Exact implementation version, independent of its artifact discriminator.
pub type ProviderVersion = BoundedText<ProviderVersionKind>;
