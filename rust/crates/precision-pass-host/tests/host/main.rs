//! The pass host: panic containment, the cooperative budget, the in-flight record and the selection of passes.
//!
//! The modules are gated with `cfg(test)` so that the test-code allowances of the lint configuration cover them.

#[cfg(test)]
mod budget;
#[cfg(test)]
mod common;
#[cfg(test)]
mod containment;
#[cfg(test)]
mod identity;
#[cfg(test)]
mod record;
#[cfg(test)]
mod resource_admission;
#[cfg(test)]
mod selection;
