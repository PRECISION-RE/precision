//! Integration tests of the git connector against repositories on disk, with the stock git executable as the
//! test oracle only.
//!
//! The modules are gated with `cfg(test)` so that the test-code allowances of the lint configuration cover them.

/// Runs the rest of the test in a process of its own whose git configuration is empty: see [`isolation`].
#[cfg(test)]
macro_rules! isolate {
    () => {
        if crate::isolation::ran_elsewhere() {
            return;
        }
    };
}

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
mod isolation;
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
