//! The decoder over yaxpeax-x86: lengths the Intel manual gives, the library's own spelling of mnemonics, and the
//! bytes that are no instruction.
//!
//! The modules are gated with `cfg(test)` so that the test-code allowances of the lint configuration cover them.

#[cfg(test)]
mod encodings;
#[cfg(test)]
mod operands;
#[cfg(test)]
mod refusals;
