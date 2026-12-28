//! The API over a real project: every request goes through the in-process transport and the Connect codec.
//!
//! The modules are gated with `cfg(test)` so that the test-code allowances of the lint configuration cover them.

#[cfg(test)]
mod analysis;
#[cfg(test)]
mod annotation;
#[cfg(test)]
mod claim_queries;
#[cfg(test)]
mod claims;
#[cfg(test)]
mod code_views;
#[cfg(test)]
mod comparison_scope;
#[cfg(test)]
mod conventions;
#[cfg(test)]
mod decisions;
#[cfg(test)]
mod dispatching;
#[cfg(test)]
mod effect_truth;
#[cfg(test)]
mod fact_queries;
#[cfg(test)]
mod function_claims;
#[cfg(test)]
mod function_queries;
#[cfg(test)]
mod listing_limits;
#[cfg(test)]
mod mapping;
#[cfg(test)]
mod project;
#[cfg(test)]
mod queries;
#[cfg(test)]
mod query_budget;
#[cfg(test)]
mod raw_call;
#[cfg(test)]
mod reference_claims;
#[cfg(test)]
mod reference_queries;
#[cfg(test)]
mod report_memo;
#[cfg(test)]
mod report_sharing;
#[cfg(test)]
mod resource_limits;
#[cfg(test)]
mod static_analysis;
#[cfg(test)]
mod store_lifecycle;
#[cfg(test)]
mod support;
#[cfg(test)]
mod tasks;
#[cfg(test)]
mod validation;

#[cfg(test)]
mod types;

#[cfg(test)]
mod policies;

#[cfg(test)]
mod conflict_reviews;

#[cfg(test)]
mod claim_decisions;

#[cfg(test)]
mod examined_analysis;

#[cfg(test)]
mod native_analysis;

#[cfg(test)]
mod conflict_actions;

#[cfg(test)]
mod source_controls;
