//! Integration tests of the git connector against repositories on disk, with the stock git executable as the
//! test oracle only.
//!
//! The modules are gated with `cfg(test)` so that the test-code allowances of the lint configuration cover them.

#[cfg(test)]
mod checkpoints;
#[cfg(test)]
mod common;
#[cfg(test)]
mod constants;
#[cfg(test)]
#[cfg(feature = "fault-injection")]
mod cut_points;
#[cfg(test)]
mod history_evaluation;
#[cfg(test)]
mod hooks;
#[cfg(test)]
mod merge_driver_registration;
#[cfg(test)]
mod operation_state;
#[cfg(test)]
mod received;
#[cfg(test)]
mod setup;
#[cfg(test)]
mod status_and_history;
#[cfg(test)]
mod validation;
