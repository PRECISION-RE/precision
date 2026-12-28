use precision_bounded_text::{BoundedText, TextKind, TextShape};

use super::constants::MAX_PRODUCER_VERSION_BYTES;

/// Kind of bounded text held by a producer version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProducerVersionKind {}

impl TextKind for ProducerVersionKind {
    const LABEL: &'static str = "producer version";
    const MAX_BYTES: usize = MAX_PRODUCER_VERSION_BYTES;
    const SHAPE: TextShape = TextShape::SingleLine;
}

/// Version of the producer of a claim.
pub type ProducerVersion = BoundedText<ProducerVersionKind>;
