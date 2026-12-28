use clap::ValueEnum;
use precision_project::DivergenceChoice;

/// The choices available to a human after comparing both versions.
#[derive(Debug, Clone, Copy, ValueEnum)]
pub(super) enum Choice {
    /// Leave the changed files in place. The other version remains in journal history.
    KeepTree,
    /// Write the recorded change. Keep the displaced versions beside the files.
    KeepRecorded,
}

impl From<Choice> for DivergenceChoice {
    fn from(choice: Choice) -> Self {
        match choice {
            Choice::KeepTree => Self::KeepTree,
            Choice::KeepRecorded => Self::KeepRecorded,
        }
    }
}
