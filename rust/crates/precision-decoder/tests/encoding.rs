//! Checked original instruction encoding spans.

use precision_binary_model::ByteCount;
use precision_decoder::{
    InstructionByteFields, InstructionByteSpan, InstructionEncodingError, InstructionLength,
};

fn span(offset: u64, length: u64) -> Result<InstructionByteSpan, InstructionEncodingError> {
    InstructionByteSpan::builder()
        .offset(ByteCount::new(offset))
        .length(ByteCount::new(length))
        .build()
}

#[test]
fn field_spans_refuse_empty_overflow_and_architectural_width_separately() {
    assert!(matches!(
        span(0, 0),
        Err(InstructionEncodingError::Empty { .. })
    ));
    assert!(matches!(
        span(u64::MAX, 2),
        Err(InstructionEncodingError::EndOverflow { .. })
    ));
    assert!(matches!(
        span(14, 2),
        Err(InstructionEncodingError::ArchitecturalWidth { .. })
    ));
    assert_eq!(span(14, 1).unwrap().end_exclusive().get(), 15);
}

#[test]
fn actual_instruction_fields_refuse_outside_and_overlapping_spans_separately() {
    let length = InstructionLength::new(5).unwrap();
    assert!(matches!(
        InstructionByteFields::builder()
            .length(length)
            .displacement(span(4, 2).unwrap())
            .build(),
        Err(InstructionEncodingError::OutsideInstruction { .. })
    ));
    assert!(matches!(
        InstructionByteFields::builder()
            .length(length)
            .displacement(span(1, 4).unwrap())
            .immediate(span(2, 2).unwrap())
            .build(),
        Err(InstructionEncodingError::Overlap { .. })
    ));
    let fields = InstructionByteFields::builder()
        .length(length)
        .immediate(span(1, 4).unwrap())
        .build()
        .unwrap();
    assert_eq!(
        fields.spans().collect::<Vec<_>>(),
        vec![span(1, 4).unwrap()]
    );
    assert_eq!(fields.length(), length);
    assert_eq!(fields.displacement(), None);
    assert_eq!(fields.second_immediate(), None);
}
