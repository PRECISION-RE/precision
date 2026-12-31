//! Integration tests of the journal over a redb store and a project tree on disk.
//!
//! The modules are gated with `cfg(test)` so that the test-code allowances of the lint configuration cover them.

#[cfg(test)]
mod appending;
#[cfg(test)]
mod attribution_levels;
#[cfg(test)]
mod checkpoints;
#[cfg(test)]
mod common;
#[cfg(test)]
mod deadline_clock;
#[cfg(test)]
mod events;
#[cfg(test)]
mod evidence_files;
#[cfg(test)]
mod external_changes;
#[cfg(test)]
#[cfg(windows)]
mod held_files;
#[cfg(test)]
mod manifest;
#[cfg(test)]
mod owned_decisions;
#[cfg(test)]
mod pre_image;
#[cfg(test)]
#[cfg(feature = "fault-injection")]
mod recovery;
#[cfg(test)]
mod revert_choice;
#[cfg(test)]
mod reverting;
#[cfg(test)]
mod schema;
#[cfg(test)]
#[cfg(feature = "fault-injection")]
mod schema_transition;
#[cfg(test)]
#[cfg(feature = "fault-injection")]
mod stopped_changes;
#[cfg(test)]
mod store_layout_admission;
#[cfg(test)]
mod tree;
#[cfg(test)]
mod type_entities;
#[cfg(test)]
mod write_bounds;

#[cfg(test)]
mod snapshots;

#[cfg(test)]
mod conflict_history;

#[cfg(test)]
mod conflict_reviews;

#[cfg(test)]
mod review_support;

#[cfg(test)]
mod conflict_actions;

#[cfg(test)]
mod source_controls;

#[cfg(test)]
mod derived_cache;
#[cfg(test)]
mod derived_publication;

#[cfg(test)]
mod dependency_admission;

#[cfg(test)]
mod physical_file_admission;

#[cfg(test)]
mod historical_store;

#[cfg(test)]
mod merge_record_images;

#[cfg(test)]
mod merge_review_images;

#[cfg(test)]
mod persistent_merge_evaluation_images;

#[cfg(test)]
#[cfg(windows)]
mod unreplaceable;
