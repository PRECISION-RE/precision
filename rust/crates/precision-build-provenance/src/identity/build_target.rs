use precision_bounded_text::{BoundedText, TextKind, TextShape};

/// Target triple text retained from the actual application compilation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BuildTargetKind {}
impl TextKind for BuildTargetKind {
    const LABEL: &'static str = "compiled target triple";
    const MAX_BYTES: usize = crate::constants::MAX_TARGET_BYTES;
    const SHAPE: TextShape = TextShape::SingleLine;
}
/// Bounded full target triple.
pub type BuildTarget = BoundedText<BuildTargetKind>;
