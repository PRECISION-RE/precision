//! Integration tests of the claim model, the policy and the resolver, through the public API only.
//!
//! The modules are gated with `cfg(test)` so that the test-code allowances of the lint configuration
//! cover the shared builders as well.

#[cfg(test)]
#[path = "../claim_fixtures/mod.rs"]
mod claim_fixtures;
#[cfg(test)]
mod claim_storage;
#[cfg(test)]
mod common;
#[cfg(test)]
mod decisions;
#[cfg(test)]
mod properties;
#[cfg(test)]
mod scenarios;

#[cfg(test)]
mod return_properties;

#[cfg(test)]
mod function_boundaries;

#[cfg(test)]
mod boundary_consistency;
#[cfg(test)]
mod checked_resolution;

#[cfg(test)]
mod image_anchors;
#[cfg(test)]
mod outranking;

#[cfg(test)]
mod call_targets;

#[cfg(test)]
mod cross_references;

#[cfg(test)]
mod switches;

#[cfg(test)]
mod conventions;

#[cfg(test)]
mod types;

#[cfg(test)]
mod type_layouts;

#[cfg(test)]
mod prototype_layouts;
#[cfg(test)]
mod type_compatibility;

#[cfg(test)]
mod resolution_actions;

#[cfg(test)]
mod fact_fixtures;

#[cfg(test)]
mod source_controls;

#[cfg(test)]
mod dependencies;
