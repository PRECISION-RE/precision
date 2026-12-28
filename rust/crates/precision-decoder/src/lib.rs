//! The decoder interface and the model of a decoded instruction.
//!
//! A decoder reads the instruction that starts at the first byte it is given and answers with its length, its
//! mnemonic in a normalized spelling and its operands as tokens of a kind. Two decoders of the same interface can
//! run over the same bytes, which is how their disagreements are found.

#![forbid(unsafe_code)]

mod decoding;
mod instruction;

pub use decoding::{DecodeError, Decoder};
pub use instruction::{
    AddressOperand, AddressOperandKind, ControlFlow, DecodedInstruction, InstructionLength,
    Mnemonic, MnemonicError, Operand, OperandKind, PointerWidth,
};
pub use instruction::{
    GuardEdge, SwitchIndexRange, SwitchInstruction, UnsignedCondition, X86Register32,
};

pub use instruction::{AbsoluteRegisterStore, RegisterAddress, X86SegmentRegister};
pub use instruction::{AccumulatorParts, RegisterCopy, StackChange, StackWrite, X86RegisterSet};
pub use instruction::{CpuFlags, MemoryImmediateStore, RegisterImmediate, TypedInstruction};
pub use instruction::{FunctionPrologue, ProloguePattern};
pub use instruction::{
    InstructionByteFields, InstructionByteSpan, InstructionEncodingError, InstructionLengthError,
};
pub use instruction::{MemoryPlace, RegisterPart, ValueLoad, ValuePlace, ValueWidth};
