use super::operand_kind::OperandKind;

/// An operand of an instruction as a token: its kind and the text a listing shows for it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Operand {
    kind: OperandKind,
    text: String,
}

impl Operand {
    /// The operand of `kind` that a listing shows as `text`.
    #[must_use]
    pub const fn new(kind: OperandKind, text: String) -> Self {
        Self { kind, text }
    }

    /// What the operand is.
    #[must_use]
    pub const fn kind(&self) -> OperandKind {
        self.kind
    }

    /// The text of the operand.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }
}
