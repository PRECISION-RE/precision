//! The decoder interface implemented over `yaxpeax-x86`, in 32-bit mode.
//!
//! This is the second decoder of the differential comparison of the linear disassembly. It is judged on the length
//! and the mnemonic of the instructions; its operands are listed as the library shows them, a relative branch
//! offset being an immediate here where the primary decoder gives the target address.

#![forbid(unsafe_code)]

mod operands;
mod yaxpeax_decoder;

pub use yaxpeax_decoder::YaxpeaxDecoder;
