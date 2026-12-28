use super::{InstructionByteSpan, InstructionEncodingError};
use crate::InstructionLength;

/// Original displacement and immediate byte spans for one actual decoded instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct InstructionByteFields {
    length: InstructionLength,
    displacement: Option<InstructionByteSpan>,
    immediate: Option<InstructionByteSpan>,
    second_immediate: Option<InstructionByteSpan>,
}

#[bon::bon]
impl InstructionByteFields {
    /// Complete nonoverlapping encoded fields inside the actual instruction.
    ///
    /// # Errors
    /// A field exceeds the instruction or overlaps another encoded field.
    #[builder(finish_fn = build)]
    pub fn new(
        length: InstructionLength,
        displacement: Option<InstructionByteSpan>,
        immediate: Option<InstructionByteSpan>,
        second_immediate: Option<InstructionByteSpan>,
    ) -> Result<Self, InstructionEncodingError> {
        let fields = Self {
            length,
            displacement,
            immediate,
            second_immediate,
        };
        for (index, span) in fields.spans().enumerate() {
            if span.end_exclusive().get() > u64::from(length.get()) {
                return Err(InstructionEncodingError::OutsideInstruction {
                    span,
                    instruction: length,
                });
            }
            for other in fields.spans().skip(index + 1) {
                if span.offset().get() < other.end_exclusive().get()
                    && other.offset().get() < span.end_exclusive().get()
                {
                    return Err(InstructionEncodingError::Overlap {
                        first: span,
                        second: other,
                    });
                }
            }
        }
        Ok(fields)
    }

    /// Actual instruction width used for field admission.
    pub const fn length(self) -> InstructionLength {
        self.length
    }

    /// Original memory displacement bytes, absent when no displacement is encoded.
    pub const fn displacement(self) -> Option<InstructionByteSpan> {
        self.displacement
    }

    /// Original first immediate bytes, absent when no first immediate is encoded.
    pub const fn immediate(self) -> Option<InstructionByteSpan> {
        self.immediate
    }

    /// Original second immediate bytes, absent when no second immediate is encoded.
    pub const fn second_immediate(self) -> Option<InstructionByteSpan> {
        self.second_immediate
    }

    /// Every original nonempty field in displacement/first/second immediate order.
    pub fn spans(self) -> impl Iterator<Item = InstructionByteSpan> {
        [self.displacement, self.immediate, self.second_immediate]
            .into_iter()
            .flatten()
    }
}
