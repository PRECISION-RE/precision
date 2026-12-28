use iced_x86::ConstantOffsets;
use precision_binary_model::ByteCount;
use precision_decoder::{
    DecodeError, InstructionByteFields, InstructionByteSpan, InstructionLength,
};

pub(super) fn fields_of(
    offsets: ConstantOffsets,
    length: InstructionLength,
) -> Result<InstructionByteFields, DecodeError> {
    InstructionByteFields::builder()
        .length(length)
        .maybe_displacement(span(
            offsets.displacement_offset(),
            offsets.displacement_size(),
        )?)
        .maybe_immediate(span(offsets.immediate_offset(), offsets.immediate_size())?)
        .maybe_second_immediate(span(
            offsets.immediate_offset2(),
            offsets.immediate_size2(),
        )?)
        .build()
        .map_err(DecodeError::Encoding)
}

fn span(offset: usize, width: usize) -> Result<Option<InstructionByteSpan>, DecodeError> {
    if width == 0 {
        return Ok(None);
    }
    InstructionByteSpan::builder()
        .offset(ByteCount::new(offset as u64))
        .length(ByteCount::new(width as u64))
        .build()
        .map(Some)
        .map_err(DecodeError::Encoding)
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use precision_decoder::{DecodeError, InstructionEncodingError};

    use super::span;

    #[test]
    fn a_span_beyond_the_architectural_width_keeps_its_encoding_cause() {
        let error = span(0, 16).unwrap_err();
        assert!(matches!(
            error,
            DecodeError::Encoding(InstructionEncodingError::ArchitecturalWidth { .. })
        ));
        assert!(error.source().unwrap().is::<InstructionEncodingError>());
    }
}
