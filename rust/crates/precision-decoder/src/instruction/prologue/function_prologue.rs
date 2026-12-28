use super::ProloguePattern;
use bon::Builder;
use std::num::NonZeroU8;

/// Complete instruction-pattern evidence, not proof of a function boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Builder)]
pub struct FunctionPrologue {
    /// Recognized frame setup form.
    pub pattern: ProloguePattern,
    /// Total encoded extent of the complete instruction sequence.
    pub length: NonZeroU8,
}

impl FunctionPrologue {
    /// Largest recognized sequence: identity move, frame-pointer push and stack-pointer copy.
    pub const MAX_INSTRUCTIONS: usize = 3;
}
