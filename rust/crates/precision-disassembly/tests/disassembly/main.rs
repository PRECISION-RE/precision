//! The linear sweep, the semantic tokens, the document, the comparison of two decoders and its explanation rules,
//! over scripted and real decoders.
//!
//! The modules are gated with `cfg(test)` so that the test-code allowances of the lint configuration cover them.

#[cfg(test)]
mod comparison;
#[cfg(test)]
mod constants;
#[cfg(test)]
mod document;
#[cfg(test)]
mod explanation;
#[cfg(test)]
mod passes;
#[cfg(test)]
mod robustness;
#[cfg(test)]
mod support;
#[cfg(test)]
mod sweep;
#[cfg(test)]
mod tokens;
