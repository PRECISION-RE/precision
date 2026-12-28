//! Loader requirements over independently assembled synthetic images.
//!
//! The modules are gated with `cfg(test)` so that the test-code allowances of the lint configuration cover them.

#[cfg(test)]
mod allocation_admission;
#[cfg(test)]
mod directories;
#[cfg(test)]
mod load_configuration;
#[cfg(test)]
mod refusals;
#[cfg(test)]
mod relocation_blocks;
#[cfg(test)]
mod robustness;
#[cfg(test)]
mod sections;
#[cfg(test)]
mod support;
