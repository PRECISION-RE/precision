/// What the connector installs in a repository so that git merges the project tree the way Precision does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositorySetup {
    merge_driver_command: String,
    local_state_directory: String,
}

impl RepositorySetup {
    /// Setup for the project merge driver and local-state exclusion.
    ///
    /// `merge_driver_command` is the base command without merge-file arguments.
    /// The caller supplies the project-owned `local_state_directory`.
    #[must_use]
    pub fn new(
        merge_driver_command: impl Into<String>,
        local_state_directory: impl Into<String>,
    ) -> Self {
        Self {
            merge_driver_command: merge_driver_command.into(),
            local_state_directory: local_state_directory.into(),
        }
    }

    /// The program git runs to merge a file of the project tree.
    #[must_use]
    pub fn merge_driver_command(&self) -> &str {
        &self.merge_driver_command
    }

    /// The directory of the local state of the project, which git ignores.
    #[must_use]
    pub fn local_state_directory(&self) -> &str {
        &self.local_state_directory
    }
}
