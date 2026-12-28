use std::ffi::{OsStr, OsString};
use std::process::{Command, Output, Stdio};

use super::constants::{CARGO_PATH_VARIABLE, DEFAULT_CARGO_PROGRAM};
use super::error::CargoRunError;

/// Launches cargo commands and returns their standard output.
///
/// Cargo is launched as a process: its library would bring libgit2 and curl, which compile C,
/// and no cargo command offers a programmatic interface for the answers the gates need.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CargoRunner {
    program: OsString,
}

impl CargoRunner {
    /// Runner for the cargo that launched the task runner, or `cargo` on the search path.
    ///
    /// `CARGO` is a variable cargo defines for its child processes, not a parameter of the task runner.
    #[must_use]
    pub fn from_environment() -> Self {
        let program = std::env::var_os(CARGO_PATH_VARIABLE)
            .unwrap_or_else(|| OsString::from(DEFAULT_CARGO_PROGRAM));
        Self { program }
    }

    /// Runner for the given cargo executable.
    #[must_use]
    pub fn with_program(program: impl Into<OsString>) -> Self {
        Self {
            program: program.into(),
        }
    }

    /// Executable this runner launches.
    #[must_use]
    pub fn program(&self) -> &OsStr {
        &self.program
    }

    /// Runs cargo with `arguments` and returns its standard output.
    ///
    /// # Errors
    ///
    /// [`CargoRunError`] when cargo cannot be launched, exits unsuccessfully or writes non-UTF-8 output.
    pub fn capture_stdout(&self, arguments: &[OsString]) -> Result<String, CargoRunError> {
        let rendered_arguments = render_arguments(arguments);
        let output = Command::new(&self.program)
            .args(arguments)
            .stdin(Stdio::null())
            .output()
            .map_err(|source| CargoRunError::Launch {
                program: self.program.to_string_lossy().into_owned(),
                source,
            })?;
        decode_output(rendered_arguments, output)
    }
}

fn decode_output(arguments: String, output: Output) -> Result<String, CargoRunError> {
    if !output.status.success() {
        return Err(CargoRunError::Failed {
            arguments,
            status: output.status,
            stdout: output.stdout,
            stderr: output.stderr,
        });
    }
    String::from_utf8(output.stdout)
        .map_err(|source| CargoRunError::OutputNotUtf8 { arguments, source })
}

fn render_arguments(arguments: &[OsString]) -> String {
    arguments
        .iter()
        .map(|argument| argument.to_string_lossy())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use super::{CargoRunError, CargoRunner};

    #[test]
    fn a_program_that_does_not_exist_is_reported_by_name() {
        let runner = CargoRunner::with_program("precision-xtask-no-such-program");
        let error = runner
            .capture_stdout(&[OsString::from("--version")])
            .unwrap_err();
        assert!(
            matches!(&error, CargoRunError::Launch { program, .. } if program == "precision-xtask-no-such-program"),
            "{error:?}"
        );
    }

    #[test]
    fn the_cargo_that_runs_the_tests_answers_its_version() {
        let runner = CargoRunner::from_environment();
        let output = runner
            .capture_stdout(&[OsString::from("--version")])
            .unwrap();
        assert!(output.starts_with("cargo "), "{output}");
    }

    #[test]
    fn a_failing_command_reports_its_arguments_and_status() {
        let runner = CargoRunner::from_environment();
        let error = runner
            .capture_stdout(&[OsString::from("precision-xtask-no-such-subcommand")])
            .unwrap_err();
        let CargoRunError::Failed { arguments, .. } = error else {
            panic!("an unknown subcommand must make cargo exit unsuccessfully");
        };
        assert_eq!(arguments, "precision-xtask-no-such-subcommand");
    }

    #[test]
    fn failed_output_retains_both_complete_byte_streams_and_the_actual_status() {
        let runner = CargoRunner::from_environment();
        let mut output = std::process::Command::new(runner.program())
            .arg("precision-xtask-no-such-subcommand")
            .output()
            .unwrap();
        assert!(!output.status.success());
        let status = output.status;
        let stdout = [
            vec![b'o'; 8192],
            vec![0xff],
            b"late assertion failure".to_vec(),
        ]
        .concat();
        let stderr = [
            vec![b'e'; 8192],
            vec![0xfe],
            b"late compiler failure".to_vec(),
        ]
        .concat();
        output.stdout.clone_from(&stdout);
        output.stderr.clone_from(&stderr);
        let error = super::decode_output("fixture".to_owned(), output).unwrap_err();
        let CargoRunError::Failed {
            status: actual,
            stdout: retained_stdout,
            stderr: retained_stderr,
            ..
        } = &error
        else {
            panic!("the original failure must remain distinct from UTF-8 decoding")
        };
        assert_eq!(*actual, status);
        assert_eq!(*retained_stdout, stdout);
        assert_eq!(*retained_stderr, stderr);
        assert!(error.to_string().contains("late assertion failure"));
        assert!(error.to_string().contains("late compiler failure"));
    }
}
