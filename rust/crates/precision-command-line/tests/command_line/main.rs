//! The command tree of the embedded contract: the commands, their environment variants, the requests they make.
//!
//! The modules are gated with `cfg(test)` so that the test-code allowances of the lint configuration cover them.

#[cfg(test)]
mod hexadecimal_fields;
#[cfg(test)]
mod listing;
#[cfg(test)]
mod requests;
#[cfg(test)]
mod selection;
#[cfg(test)]
mod support;
#[cfg(test)]
mod tree;
