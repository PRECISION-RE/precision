//! Integration tests of the project format through its public API only.
//!
//! The modules are gated with `cfg(test)` so that the test-code allowances of the lint configuration cover the
//! shared builders as well.

#[cfg(test)]
mod common;
#[cfg(test)]
mod durable_files;
#[cfg(test)]
mod entity_files;
#[cfg(test)]
mod manifest;
#[cfg(test)]
mod merging;
#[cfg(test)]
mod selected_analysis;
#[cfg(test)]
mod tree;

#[cfg(test)]
mod conflict_files;

#[cfg(test)]
mod conflict_revisions;
mod namespace_evidence;

#[cfg(test)]
mod dependency_admission;

#[cfg(test)]
mod merge_records;

#[cfg(test)]
mod merge_evaluation;

#[cfg(test)]
mod multi_parent_files;

#[cfg(test)]
mod entity_merge_evaluation;

#[cfg(test)]
mod manifest_merge_evaluation;

#[cfg(test)]
mod byte_merge_evaluation;

#[cfg(test)]
mod persistent_merge_evaluation;

#[cfg(test)]
mod persistent_merge_producers;

#[cfg(test)]
mod project_merge_findings;

#[cfg(test)]
mod historical_merge_base;

#[cfg(test)]
mod historical_merge_inputs;
#[cfg(test)]
mod historical_merge_refusal;
#[cfg(test)]
mod historical_project_evaluation;
#[cfg(test)]
mod history_fixture;

#[cfg(test)]
mod merge_record_codec;

#[cfg(test)]
mod merge_record_sets;

#[cfg(test)]
mod entity_merge_records;

#[cfg(test)]
mod manifest_merge_records;

#[cfg(test)]
mod merge_reviews;

#[cfg(test)]
mod merge_review_files;

#[cfg(test)]
mod evidence_files;
