use precision_bounded_text::{BoundedText, TextKind, TextShape};

/// Requested Cargo build profile.
pub type ProfileName = BoundedText<ProfileNameKind>;

/// Profile admission owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileNameKind {}

impl TextKind for ProfileNameKind {
    const LABEL: &'static str = "Cargo profile";
    const MAX_BYTES: usize = super::super::constants::MAX_CARGO_NAME_BYTES;
    const SHAPE: TextShape = TextShape::SingleLine;
}
