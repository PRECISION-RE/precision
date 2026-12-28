//! The registry built from the embedded contract and from fixture contracts that break a guardrail.
//!
//! The modules are gated with `cfg(test)` so that the test-code allowances of the lint configuration cover them.

#[cfg(test)]
mod embedded;
#[cfg(test)]
mod product_texts;
#[cfg(test)]
mod refused;
#[cfg(test)]
mod support;
#[cfg(test)]
mod text_origins;
