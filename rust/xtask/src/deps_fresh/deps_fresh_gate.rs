use super::checked_package_reader::read_workspace_inventory;
use super::error::DepsFreshError;
use super::freshness_report::FreshnessReport;
use super::registry_refresh::refresh_registry_index;
use super::sparse_index_versions::SparseIndexVersions;
use super::waiver_register::WaiverRegister;
use crate::cargo::CargoRunner;
use crate::workspace::WorkspaceFiles;

/// Freshness gate: the workspace requires and locks the newest versions its registry offers.
#[derive(Debug)]
pub struct DepsFreshGate<'a> {
    files: &'a WorkspaceFiles,
    runner: &'a CargoRunner,
}

impl<'a> DepsFreshGate<'a> {
    /// Gate of the workspace described by `files`, reaching cargo through `runner`.
    #[must_use]
    pub const fn new(files: &'a WorkspaceFiles, runner: &'a CargoRunner) -> Self {
        Self { files, runner }
    }

    /// Compares the declarations and the lock file with the newest registry versions.
    ///
    /// With `refresh_index`, the registry index cache is refreshed through cargo first;
    /// without it the cache is used as it stands.
    ///
    /// # Errors
    ///
    /// [`DepsFreshError`] when the waiver register, the metadata, the registry index or cargo fails.
    pub fn run(&self, refresh_index: bool) -> Result<FreshnessReport, DepsFreshError> {
        let waivers = WaiverRegister::read(&self.files.waiver_register())?;
        let inventory = read_workspace_inventory(self.runner, self.files)?;
        if refresh_index {
            refresh_registry_index(self.runner, self.files, &inventory.unlocked_crates())?;
        }
        let index = SparseIndexVersions::open()?;
        FreshnessReport::assess(
            &inventory.packages,
            &index,
            inventory.available_rust.as_ref(),
            &waivers,
        )
    }
}
