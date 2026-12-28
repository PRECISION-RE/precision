//! The length, the encoded fields and the decoding refusal of an instruction.

mod constants;
mod decode_error;
mod instruction_byte_span;
mod instruction_byte_span_source;
mod instruction_byte_span_wire;
mod instruction_encoding_error;
mod instruction_length;
mod instruction_length_error;
mod instruction_length_source;
mod instruction_length_wire;

pub use constants::MAX_INSTRUCTION_LENGTH;
pub use decode_error::DecodeError;
pub use instruction_byte_span::InstructionByteSpan;
pub use instruction_encoding_error::InstructionEncodingError;
pub use instruction_length::InstructionLength;
pub use instruction_length_error::InstructionLengthError;
