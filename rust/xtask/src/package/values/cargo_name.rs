use precision_bounded_text::{BoundedText, TextKind, TextShape};

/// Bounded Cargo package or target name.
pub type CargoName = BoundedText<CargoNameKind>;

/// Cargo name admission owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CargoNameKind {}

impl TextKind for CargoNameKind {
    const LABEL: &'static str = "Cargo package or target name";
    const MAX_BYTES: usize = super::super::constants::MAX_CARGO_NAME_BYTES;
    const SHAPE: TextShape = TextShape::SingleLine;
}
