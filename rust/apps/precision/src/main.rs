//! The Precision binary: the operations run directly, served as a daemon, or called on a running daemon.

mod application;
mod arguments;
mod commands;
mod composition;
mod configuration;
mod constants;
mod error;
#[cfg(feature = "fault-injection")]
mod fault_injection;
mod logging;
mod output;
mod provenance;
mod startup_line;

use std::process::ExitCode;

fn main() -> ExitCode {
    // First: a file put at the path of the executable later is never taken for the running one.
    provenance::open_running_executable();
    application::Application::run()
}
