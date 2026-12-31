//! Integration tests of the project coordinator over a redb store and a git repository on disk, with the stock git
//! executable as the test oracle only.
//!
//! The modules are gated with `cfg(test)` so that the test-code allowances of the lint configuration cover them.

#[cfg(test)]
mod checkpointing;
#[cfg(test)]
mod common;
#[cfg(test)]
mod external_changes;
#[cfg(test)]
mod inputs;
#[cfg(test)]
mod manifest_changes;
#[cfg(test)]
mod opening;
#[cfg(test)]
#[cfg(feature = "fault-injection")]
mod persisted_transition;
#[cfg(test)]
#[cfg(feature = "fault-injection")]
mod power_cut;
#[cfg(test)]
mod received;
#[cfg(test)]
#[cfg(feature = "fault-injection")]
mod recovery;
#[cfg(test)]
mod store_layout_lift;
