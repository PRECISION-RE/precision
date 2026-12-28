use precision_bounded_text::{BoundedText, TextKind, TextShape};

use super::constants::MAX_PRODUCER_NAME_BYTES;

/// Kind of bounded text held by a producer name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProducerNameKind {}

impl TextKind for ProducerNameKind {
    const LABEL: &'static str = "producer name";
    const MAX_BYTES: usize = MAX_PRODUCER_NAME_BYTES;
    const SHAPE: TextShape = TextShape::SingleLine;
}

/// Name of the pass, importer, plugin or surface that produced a claim.
pub type ProducerName = BoundedText<ProducerNameKind>;
