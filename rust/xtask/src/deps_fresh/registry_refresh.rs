use std::ffi::OsString;

use super::error::DepsFreshError;
use crate::cargo::CargoRunner;
use crate::workspace::WorkspaceFiles;

/// Refreshes the registry index cache for every crate the gate reads.
///
/// A dry-run update re-resolves the graph from the registry, which makes cargo fetch the index
/// entry of each locked crate into the cache, without touching the lock file.
/// A crate that is declared but not locked is fetched by an info lookup.
///
/// # Errors
///
/// [`DepsFreshError::Cargo`] when cargo cannot reach the registry or resolve the graph.
pub(super) fn refresh_registry_index(
    runner: &CargoRunner,
    files: &WorkspaceFiles,
    unlocked_crates: &[String],
) -> Result<(), DepsFreshError> {
    runner.capture_stdout(&[
        OsString::from("update"),
        OsString::from("--dry-run"),
        OsString::from("--manifest-path"),
        files.manifest().into_os_string(),
    ])?;
    for crate_name in unlocked_crates {
        runner.capture_stdout(&[OsString::from("info"), OsString::from(crate_name)])?;
    }
    Ok(())
}
