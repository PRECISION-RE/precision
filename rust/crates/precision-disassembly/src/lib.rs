//! Linear disassembly of the code of an image, its presentation as LSP semantic tokens, and the comparison of two
//! decoders.
//!
//! The linear sweep decodes a run of bytes front to back through the decoder interface; a byte that starts no
//! instruction is listed as an invalid byte and the sweep goes on with the next one. The sweep runs as a pass of the
//! pass host. Its result is presented as the lines of a disassembly document with semantic tokens in the relative
//! encoding of LSP 3.18, whose legend this crate defines. The comparison runs a second decoder at each instruction
//! start of the first and lists every disagreement on length or mnemonic with its bytes and, when a rule explains
//! it, the class of its explanation.

#![forbid(unsafe_code)]

mod code;
mod comparison;
mod document;
mod explanation;
mod sweep;
mod tokens;

pub use code::{SectionCode, SectionCodeError};
pub use comparison::{
    ComparedPosition, ComparisonReport, DecoderComparison, DecoderComparisonPass, DecoderVerdict,
    Disagreement,
};
pub use document::{DisassemblyDocument, DocumentError, InstructionLine};
pub use explanation::ExplanationClass;
pub use sweep::{
    Disassembly, LINEAR_DISASSEMBLY_PASS_NAME, LinearDisassembly, LinearSweep, SweepEntry,
    SweepError,
};
pub use tokens::{
    SemanticToken, TokenError, TokenLegend, TokenType, decode_relative, encode_relative,
};
