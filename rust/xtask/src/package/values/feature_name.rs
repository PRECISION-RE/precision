use precision_bounded_text::{BoundedText, TextKind, TextShape};

/// Cargo feature selected for the production application.
pub type FeatureName = BoundedText<FeatureNameKind>;

/// Feature admission owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeatureNameKind {}

impl TextKind for FeatureNameKind {
    const LABEL: &'static str = "Cargo feature";
    const MAX_BYTES: usize = super::super::constants::MAX_CARGO_NAME_BYTES;
    const SHAPE: TextShape = TextShape::SingleLine;
}
