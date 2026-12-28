use precision_bounded_text::{BoundedText, TextKind, TextShape, TextValueError};

use super::constants::{MAX_PASS_NAME_BYTES, PASS_NAME_LABEL};

/// The kind of text a pass name is: one line of at most [`MAX_PASS_NAME_BYTES`] bytes.
#[derive(Debug, Clone, Copy)]
pub struct PassNameKind;

impl TextKind for PassNameKind {
    const LABEL: &'static str = PASS_NAME_LABEL;
    const MAX_BYTES: usize = MAX_PASS_NAME_BYTES;
    const SHAPE: TextShape = TextShape::SingleLine;
}

/// The name of a pass.
pub type PassName = BoundedText<PassNameKind>;

/// Failure to make a pass name.
pub type PassNameError = TextValueError;
