use precision_bounded_text::{BoundedText, TextKind, TextShape};

/// Text kind for the full implementation name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProviderNameKind {}

impl TextKind for ProviderNameKind {
    const LABEL: &'static str = "provider implementation name";
    const MAX_BYTES: usize = super::constants::MAX_PROVIDER_NAME_BYTES;
    const SHAPE: TextShape = TextShape::SingleLine;
}

/// Full name of the implementation supplying the attestation.
pub type ProviderName = BoundedText<ProviderNameKind>;
