use precision_store::Store;
use precision_version_control::VersionControl;

use super::open_report::OpenReport;
use crate::coordinator::Project;

/// The result of opening a project: the project, or the typed outcome of the single-writer rule.
#[derive(Debug)]
pub enum OpenOutcome<S: Store, V: VersionControl> {
    /// The project is open for writing in this process.
    Opened {
        /// The project.
        project: Box<Project<S, V>>,
        /// What opening did to bring its parts in line.
        report: OpenReport,
    },
    /// Another process holds the project for writing: a direct command becomes a client of that process.
    AlreadyOpen,
}
