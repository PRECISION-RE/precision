use std::io;

use crate::constants::MERGE_DRIVER_COMMAND;

/// The command git runs as the merge driver of the project tree: this binary, in its merge-driver subcommand.
///
/// # Errors
///
/// [`io::Error`] when the path of the running executable cannot be read.
pub(crate) fn merge_driver_command() -> io::Result<String> {
    let executable = std::env::current_exe()?;
    Ok(format!(
        "\"{}\" {MERGE_DRIVER_COMMAND}",
        executable.to_string_lossy().replace('\\', "/")
    ))
}
