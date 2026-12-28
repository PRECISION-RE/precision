//! The descriptor model, the guardrails and the projections of the API contract, over fixtures compiled from
//! sources held in memory and over the contract sources of the repository.
//!
//! The modules are gated with `cfg(test)` so that the test-code allowances of the lint configuration cover them.

#[cfg(test)]
mod command_line;
#[cfg(test)]
mod compatibility;
#[cfg(test)]
mod compiling;
#[cfg(test)]
mod descriptors;
#[cfg(test)]
mod guardrails;
#[cfg(test)]
mod locations;
#[cfg(test)]
mod package_imports;
#[cfg(test)]
mod rules;
#[cfg(test)]
mod schema_kinds;
#[cfg(test)]
mod schema_rules;
#[cfg(test)]
mod support;
