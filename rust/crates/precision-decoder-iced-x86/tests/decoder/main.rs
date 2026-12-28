//! The decoder over iced-x86: the instructions of the manuals, their operands, and the bytes that are no instruction.
//!
//! Lengths and mnemonics are the ones the Intel manual gives for each encoding, not what a run printed.
//!
//! The modules are gated with `cfg(test)` so that the test-code allowances of the lint configuration cover them.

#[cfg(test)]
mod encodings;
#[cfg(test)]
mod operands;
#[cfg(test)]
mod refusals;

#[cfg(test)]
mod prologues;
mod segment_stores;
#[cfg(test)]
mod typed;
