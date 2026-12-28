//! The decoder interface implemented over `iced-x86`, in 32-bit mode.
//!
//! This is the primary decoder of the linear disassembly. Operands are written in Intel syntax.

#![forbid(unsafe_code)]

mod reproducibility;
pub use reproducibility::AttestedIcedDecoder;

mod constants;
mod flow;
mod iced_decoder;
mod operands;
mod switch;
mod typed;

pub use iced_decoder::IcedDecoder;
