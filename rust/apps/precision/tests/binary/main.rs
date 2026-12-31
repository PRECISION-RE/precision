//! The binary run as a process: its commands, the daemon and the project it leaves behind.
//!
//! The modules are gated with `cfg(test)` so that the test-code allowances of the lint configuration cover them.

#[cfg(test)]
mod configuration;
#[cfg(test)]
mod constants;
#[cfg(test)]
mod daemon;
#[cfg(test)]
mod daemon_loss;
#[cfg(test)]
mod decision_notice;
#[cfg(test)]
mod discard_report;
#[cfg(test)]
mod errors;
#[cfg(test)]
mod executable_identity;
#[cfg(test)]
#[cfg(feature = "mcp")]
mod generated_windows;
#[cfg(test)]
#[cfg(windows)]
mod held_entry;
#[cfg(test)]
mod lift_store_layout;
#[cfg(test)]
#[cfg(feature = "mcp")]
mod mcp;
#[cfg(test)]
#[cfg(feature = "mcp")]
mod mcp_pages;
#[cfg(test)]
mod merge_driver;
#[cfg(test)]
mod merge_driver_registration;
#[cfg(test)]
mod native_analysis;
#[cfg(test)]
mod opening;
#[cfg(test)]
mod opening_fixtures;
#[cfg(test)]
mod operations;
#[cfg(test)]
mod pagination;
#[cfg(test)]
mod passes;
#[cfg(test)]
#[cfg(feature = "mcp")]
mod project_sharing;
#[cfg(test)]
mod provenance;
#[cfg(test)]
mod received_project;
#[cfg(test)]
#[cfg(feature = "fault-injection")]
mod recovery;
#[cfg(test)]
mod session_checkpoint;
#[cfg(test)]
mod support;
#[cfg(test)]
#[cfg(feature = "mcp")]
mod undo_ownership;
