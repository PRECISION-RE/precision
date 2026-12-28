use std::ffi::OsString;
use std::fs;

use precision_fixtures::{NATIVE_SEMANTICS_RECEIPT_PREFIX, NativeSemanticsReceipt};

use super::NativeSemanticsError;
use super::constants::{BASELINE_PATH, ORACLE_TEST};
use super::native_semantics_baseline::NativeSemanticsBaseline;
use crate::{CargoRunner, GateOutcome, WorkspaceFiles};

/// Read-only native-output check and explicit forward-version baseline re-derivation.
#[derive(Debug)]
pub struct NativeSemanticsGate<'a> {
    files: &'a WorkspaceFiles,
    runner: &'a CargoRunner,
}

impl<'a> NativeSemanticsGate<'a> {
    /// Gate over the selected workspace and its native fixture executable.
    #[must_use]
    pub const fn new(files: &'a WorkspaceFiles, runner: &'a CargoRunner) -> Self {
        Self { files, runner }
    }

    /// Compares complete native output with its committed pairing without writing it.
    ///
    /// # Errors
    /// Typed fixture execution, receipt and baseline-read failures.
    pub fn check(&self) -> Result<GateOutcome, NativeSemanticsError> {
        let actual = self.observe()?;
        let baseline = self.baseline()?;
        Ok(GateOutcome::new(
            baseline.matches(&actual),
            format!(
                "native semantics: actual {} {}, baseline {} {}; {} fixtures\n",
                actual.version,
                actual.digest,
                baseline.version,
                baseline.digest,
                actual.fixtures.len(),
            ),
        ))
    }

    /// Re-derives the committed pairing only after a forward semantics-version assignment.
    ///
    /// # Errors
    /// Typed execution, parsing, version-advance and baseline-write failures.
    pub fn write_baseline(&self) -> Result<GateOutcome, NativeSemanticsError> {
        let actual = self.observe()?;
        let baseline = self.baseline()?;
        let replacement = baseline.replacement(&actual)?;
        let path = self.files.root().join(BASELINE_PATH);
        if !baseline.matches(&actual) {
            fs::write(&path, replacement)
                .map_err(|source| NativeSemanticsError::Write { path, source })?;
        }
        Ok(GateOutcome::new(
            true,
            format!(
                "native semantics baseline: {} {}; {} fixtures\n",
                actual.version,
                actual.digest,
                actual.fixtures.len(),
            ),
        ))
    }

    fn baseline(&self) -> Result<NativeSemanticsBaseline, NativeSemanticsError> {
        let path = self.files.root().join(BASELINE_PATH);
        let text = fs::read_to_string(&path)
            .map_err(|source| NativeSemanticsError::Read { path, source })?;
        NativeSemanticsBaseline::parse(&text)
    }

    fn observe(&self) -> Result<NativeSemanticsReceipt, NativeSemanticsError> {
        let arguments = self.oracle_arguments(std::env::var_os("CARGO_TARGET_DIR"));
        parse_receipt(&self.runner.capture_stdout(&arguments)?)
    }

    fn oracle_arguments(&self, target_directory: Option<OsString>) -> Vec<OsString> {
        let target = target_directory
            .filter(|directory| !directory.is_empty())
            .unwrap_or_else(|| self.files.root().join("../target").into_os_string());
        vec![
            OsString::from("test"),
            OsString::from("--manifest-path"),
            self.files.manifest().into_os_string(),
            OsString::from("--target-dir"),
            target,
            OsString::from("--locked"),
            OsString::from("-p"),
            OsString::from("precision-operations"),
            OsString::from("--test"),
            OsString::from("operations"),
            OsString::from("--all-features"),
            OsString::from(ORACLE_TEST),
            OsString::from("--"),
            OsString::from("--exact"),
            OsString::from("--ignored"),
            OsString::from("--nocapture"),
        ]
    }
}

fn parse_receipt(output: &str) -> Result<NativeSemanticsReceipt, NativeSemanticsError> {
    let mut receipts = output
        .lines()
        .filter_map(|line| line.strip_prefix(NATIVE_SEMANTICS_RECEIPT_PREFIX));
    let json = receipts
        .next()
        .ok_or(NativeSemanticsError::MissingReceipt)?;
    if receipts.next().is_some() {
        return Err(NativeSemanticsError::DuplicateReceipt);
    }
    let receipt: NativeSemanticsReceipt =
        serde_json::from_str(json).map_err(NativeSemanticsError::Receipt)?;
    if receipt.fixtures.is_empty() {
        return Err(NativeSemanticsError::EmptyFixtures);
    }
    Ok(receipt)
}

#[cfg(test)]
mod tests;
