//! Entry point of the workspace gates: parses the command line, runs the gate and reports.

use std::process::ExitCode;

use clap::Parser;
use xtask::{CommandLine, run};

#[expect(
    clippy::print_stdout,
    reason = "the report of the gate is the task runner's own output"
)]
fn main() -> anyhow::Result<ExitCode> {
    let command_line = CommandLine::parse();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_max_level(command_line.log_level)
        .finish();
    tracing::subscriber::set_global_default(subscriber)?;
    let outcome = run(&command_line)?;
    print!("{}", outcome.report());
    Ok(if outcome.passed() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}
