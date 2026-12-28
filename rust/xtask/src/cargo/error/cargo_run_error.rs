use std::io;

use thiserror::Error;

/// Failure running a cargo command.
#[derive(Debug, Error)]
pub enum CargoRunError {
    /// The cargo executable could not be launched.
    #[error("could not launch cargo `{program}`")]
    Launch {
        /// Program that failed to start.
        program: String,
        /// Operating-system error.
        #[source]
        source: io::Error,
    },
    /// Cargo ran and exited unsuccessfully.
    #[error("`cargo {arguments}` failed with {status}: {stderr_text}\n{stdout_text}", stderr_text = String::from_utf8_lossy(.stderr), stdout_text = String::from_utf8_lossy(.stdout))]
    Failed {
        /// Arguments given to cargo.
        arguments: String,
        /// Actual operating-system child exit status.
        status: std::process::ExitStatus,
        /// Complete original error-stream bytes.
        stderr: Vec<u8>,
        /// Complete original output bytes, including test-harness diagnostics.
        stdout: Vec<u8>,
    },
    /// Cargo wrote output that is not UTF-8.
    #[error("`cargo {arguments}` wrote output that is not UTF-8")]
    OutputNotUtf8 {
        /// Arguments given to cargo.
        arguments: String,
        /// Decoding error.
        #[source]
        source: std::string::FromUtf8Error,
    },
}
