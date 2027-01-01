//! What the binary writes to its standard output and error: the only place it does.
//!
//! Everything written to standard error is text to read: a name of a record cannot drive the terminal there.

use std::io::Write;

mod checkpoint_notice;
mod diagnostics;
mod report;
mod shown;
mod written_path;

pub(crate) use checkpoint_notice::CheckpointNotice;
pub(crate) use diagnostics::Diagnostics;
pub(crate) use report::{Lines, Report};
pub(crate) use written_path::{exactly, written};

/// Writes the local recovery record directly so a binary file needs no second copy as JSON.
pub(crate) fn recovery(
    record: &impl serde::Serialize,
) -> Result<(), crate::error::ApplicationError> {
    use crate::error::ApplicationError;

    let mut output = std::io::BufWriter::new(std::io::stdout().lock());
    serde_json::to_writer(&mut output, record).map_err(ApplicationError::RecoveryRecord)?;
    output
        .write_all(b"\n")
        .and_then(|()| output.flush())
        .map_err(ApplicationError::RecoveryOutput)
}

/// Writes a canonical protocol record, propagating output failures.
pub(crate) fn record(encoded: &[u8]) -> std::io::Result<()> {
    let mut output = std::io::stdout().lock();
    output.write_all(encoded)?;
    output.flush()
}

/// Writes `text` and a line break to the standard output.
#[expect(
    clippy::print_stdout,
    reason = "the answer of a command is the output of the binary"
)]
pub(crate) fn line(text: &str) {
    println!("{text}");
    std::io::stdout().flush().ok();
}

/// Writes a notice of one line to standard error, keeping command and protocol output separate.
#[expect(
    clippy::print_stderr,
    reason = "application notices use stderr while stdout carries command or protocol output"
)]
pub(crate) fn notice(text: &str) {
    eprintln!("{}", shown::shown(text));
}

/// Writes the lines of a failure to the standard error.
#[expect(
    clippy::print_stderr,
    reason = "the failure of a command is reported on the error output of the binary"
)]
pub(crate) fn failure<T: Lines + ?Sized>(report: &T) {
    for line in report.lines_of_failure().iter() {
        eprintln!("{}", shown::shown(line));
    }
}
