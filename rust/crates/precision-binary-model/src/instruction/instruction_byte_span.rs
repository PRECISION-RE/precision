use crate::ByteCount;
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

use super::InstructionEncodingError;
use super::InstructionLength;

/// Nonempty encoded-field bytes within the architectural instruction width.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "SpanRecord", into = "SpanRecord")]
pub struct InstructionByteSpan {
    offset: ByteCount,
    length: ByteCount,
}

/// Serialized form of an encoded field, checked again when it is read back.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = SpanRecordView)]
#[wire_source(error = SpanRecordSourceError, constructed, buffered_error = SpanRecordBufferedSourceError)]
pub struct SpanRecord {
    offset: ByteCount,
    length: ByteCount,
}

impl From<InstructionByteSpan> for SpanRecord {
    fn from(span: InstructionByteSpan) -> Self {
        Self {
            offset: span.offset,
            length: span.length,
        }
    }
}

impl TryFrom<SpanRecord> for InstructionByteSpan {
    type Error = InstructionEncodingError;

    fn try_from(record: SpanRecord) -> Result<Self, Self::Error> {
        Self::builder()
            .offset(record.offset)
            .length(record.length)
            .build()
    }
}

#[bon::bon]
impl InstructionByteSpan {
    /// Exact original encoded field, independently of a specific opcode.
    ///
    /// # Errors
    /// Empty field or complete span beyond the architectural instruction width.
    #[builder(finish_fn = build)]
    pub fn new(offset: ByteCount, length: ByteCount) -> Result<Self, InstructionEncodingError> {
        if length.get() == 0 {
            return Err(InstructionEncodingError::Empty { offset });
        }
        let end = offset
            .get()
            .checked_add(length.get())
            .ok_or(InstructionEncodingError::EndOverflow { offset, length })?;
        if end > u64::from(InstructionLength::longest().get()) {
            return Err(InstructionEncodingError::ArchitecturalWidth { offset, length });
        }
        Ok(Self { offset, length })
    }

    /// Original offset from the instruction's first byte.
    pub const fn offset(self) -> ByteCount {
        self.offset
    }

    /// Complete original encoded-field width.
    pub const fn length(self) -> ByteCount {
        self.length
    }

    /// Exclusive encoded-field end within the architectural instruction width.
    pub const fn end_exclusive(self) -> ByteCount {
        ByteCount::new(self.offset.get() + self.length.get())
    }
}

#[cfg(test)]
mod tests {
    use super::InstructionByteSpan;

    #[test]
    fn a_deserialized_span_is_checked_like_a_constructed_one() {
        assert!(
            serde_json::from_str::<InstructionByteSpan>(r#"{"offset":"0","length":"0"}"#).is_err()
        );
        assert!(
            serde_json::from_str::<InstructionByteSpan>(r#"{"offset":"0","length":"16"}"#).is_err()
        );
        let span: InstructionByteSpan =
            serde_json::from_str(r#"{"offset":"1","length":"2"}"#).unwrap();
        assert_eq!(span.end_exclusive().get(), 3);
    }
}
