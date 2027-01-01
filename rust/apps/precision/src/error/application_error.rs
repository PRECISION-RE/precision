use std::io;
use std::path::PathBuf;

use precision_api::CallFailure;
use precision_bounded_text::TextValueError;
use precision_command_line::CommandLineError;
use precision_contract_projection::{CliModelError, DescriptorError};
use precision_operations::OperationError;
use precision_project::ProjectError;
use precision_project_format::{FileChangeRefusal, MergeError, ReadError};
use precision_registry::RegistryError;
use precision_transport::{ExchangeError, TransportError};
use precision_version_control::VersionControlError;
use thiserror::Error;

use super::{MergeStage, address_remedy, received_remedy};
use crate::output::written;

const DAEMON_UNAVAILABLE: &str = "the daemon of the project cannot be used";

/// Why a command of the binary failed.
#[derive(Debug, Error)]
pub(crate) enum ApplicationError {
    /// Compiled provenance contains an invalid bounded value.
    #[error("compiled build provenance is invalid")]
    BuildIdentity(#[source] TextValueError),
    /// Compiled canonical provenance cannot be read.
    #[error("compiled build provenance cannot be read")]
    BuildIdentityRecord(#[source] precision_project_format::RecordError),
    /// Compiled provenance cannot be encoded.
    #[error("compiled build provenance cannot be encoded")]
    BuildIdentityEncoding(#[source] precision_project_format::RecordError),
    /// The identity diagnostic cannot reach standard output.
    #[error("compiled build provenance cannot be written")]
    BuildIdentityOutput(#[source] io::Error),
    /// A built-in provider descriptor cannot be constructed.
    #[error("the provider descriptor is invalid")]
    ProviderDescriptor(#[from] precision_reproducibility::DescriptorError),
    /// The client stated on the command line is refused.
    #[error("the client is refused")]
    ClientRefused(#[source] TextValueError),
    /// The author stated on the command line is refused.
    #[error("the author is refused")]
    AuthorRefused(#[source] TextValueError),
    /// The model stated on the command line is refused.
    #[error("the model is refused")]
    ModelRefused(#[source] TextValueError),
    /// The directory is not a Precision project.
    #[error(
        "{} is not a Precision project: run `precision init` for it first, naming it with --project",
        written(path)
    )]
    NotAProject {
        /// The directory.
        path: PathBuf,
    },
    /// Another process holds the project and the command may not become its client.
    #[error("another process holds the project for writing")]
    ProjectHeld,
    /// The report belongs to a store that a local session must be able to open.
    #[error(
        "discard-report needs exclusive access to an admitted project, close its daemon and use --mode direct"
    )]
    ReportNeedsDirectAccess,
    /// Nothing still matches both pieces of the report refusal.
    #[error("the report was replaced, changed or removed, no report was discarded")]
    ReportChanged,
    /// The local recovery command cannot be forwarded to a daemon.
    #[error("file recovery needs exclusive local access, close the project and use --mode direct")]
    RecoveryNeedsDirectAccess,
    /// A choice and the identity of the review always travel together.
    #[error("supply both --choice and --reviewed to resolve a pending change")]
    IncompleteRecoveryChoice,
    /// The review or result could not be written.
    #[error("the recovery record could not be written")]
    RecoveryRecord(#[source] serde_json::Error),
    /// The recovery record could not be flushed.
    #[error("the recovery record could not be flushed")]
    RecoveryOutput(#[source] io::Error),
    /// Another process holds the project and its daemon cannot be used.
    #[error(
        "the request was not sent because another process holds the project for writing and its daemon cannot be used"
    )]
    HeldWithoutDaemon(#[source] TransportError),
    /// The daemon of the project cannot be used.
    #[error("{DAEMON_UNAVAILABLE}")]
    Daemon(#[from] TransportError),
    /// The project failed.
    #[error("the project failed")]
    Project(#[from] ProjectError),
    /// An operation failed.
    #[error("the operation failed")]
    Operation(#[from] OperationError),
    /// A checkpoint failed after the project was opened.
    #[error("the project checkpoint failed")]
    Checkpoint(#[source] OperationError),
    /// A session met an entry that is recorded and that it cannot write yet.
    #[error("a recorded entry is not yet written to the tree")]
    PendingEntry(#[source] OperationError),
    /// Version control failed.
    #[error("version control failed")]
    VersionControl(#[from] VersionControlError),
    /// A command line could not be turned into a request.
    #[error("the command line is refused")]
    CommandLine(#[from] CommandLineError),
    /// The daemon or the process answered the call with an error.
    #[error("{}", match .0 {
        CallFailure::NotSent(ExchangeError::NotConnected(_)) => DAEMON_UNAVAILABLE,
        _ => "the call failed",
    })]
    Call(#[from] CallFailure),
    /// The descriptor set of the contract cannot be read.
    #[error("the descriptor set of the contract cannot be read")]
    Descriptor(#[from] DescriptorError),
    /// The command model of the contract cannot be built.
    #[error("the command model of the contract cannot be built")]
    CommandModel(#[from] CliModelError),
    /// The registry of the operations cannot be built.
    #[error("the registry of the operations cannot be built")]
    Registry(#[from] RegistryError),
    /// Operations of the registry have no handler.
    #[error("the operations {operations:?} have no handler")]
    Unserved {
        /// The paths of the operations.
        operations: Vec<String>,
    },
    /// A file cannot be handled.
    #[error("{} cannot be handled", path.display())]
    Io {
        /// The file.
        path: PathBuf,
        /// What the system reported.
        #[source]
        source: io::Error,
    },
    /// Files of the project tree cannot be merged.
    #[error("the merge is refused")]
    Merge(#[from] MergeError),
    /// A version of a file to merge cannot be read.
    #[error("a file cannot be read")]
    Read(#[from] ReadError),
    /// The merge driver refused a step of the merge of a file of the project tree.
    #[error("the merge driver refused {project_path} at the {stage} step")]
    MergeRefused {
        /// Path of the file in the project tree.
        project_path: String,
        /// The step that was refused.
        stage: MergeStage,
        /// Why the step was refused.
        #[source]
        source: Box<ApplicationError>,
    },
    /// The merge driver panicked while it merged a file of the project tree.
    #[error("the merge driver panicked while it merged {project_path}")]
    MergePanicked {
        /// Path of the file in the project tree.
        project_path: String,
    },
    /// The options of the command line cannot be read back.
    #[error("the options of the command line are refused")]
    Arguments(#[source] clap::Error),
    /// The tools of the MCP server cannot be built.
    #[cfg(feature = "mcp")]
    #[error("the tools of the MCP server cannot be built")]
    McpSetup(#[from] precision_mcp::McpSetupError),
    /// The MCP server cannot start.
    #[cfg(feature = "mcp")]
    #[error("the MCP server cannot start")]
    McpStart(#[source] precision_error_cause::Cause<Box<rmcp::service::ServerInitializeError>>),
    /// The task that serves MCP ended abnormally.
    #[cfg(feature = "mcp")]
    #[error("the MCP server ended abnormally")]
    McpEnd(#[source] tokio::task::JoinError),
    /// The configuration file cannot be read.
    #[error("the configuration file {} cannot be read", path.display())]
    ConfigurationFileUnreadable {
        /// The file.
        path: PathBuf,
        /// What the system reported.
        #[source]
        source: io::Error,
    },
    /// The configuration file is not a TOML document of the settings.
    #[error("the configuration file {} is malformed", path.display())]
    ConfigurationFileMalformed {
        /// The file.
        path: PathBuf,
        /// What is wrong with it.
        #[source]
        source: toml::de::Error,
    },
    /// The configuration file holds a key that names no setting.
    #[error("the configuration file {} holds the key {key:?}, which names no setting; the settings are {known}", path.display())]
    ConfigurationKeyUnknown {
        /// The file.
        path: PathBuf,
        /// The key.
        key: String,
        /// The names of the settings.
        known: String,
    },
    /// The logging cannot be installed.
    #[error("the logging cannot be installed")]
    Logging(#[source] tracing::subscriber::SetGlobalDefaultError),
    /// The cut point named for the fault injection does not exist.
    #[cfg(feature = "fault-injection")]
    #[error("{name:?} is no cut point")]
    UnknownCutPoint {
        /// The name given.
        name: String,
    },
    /// A checkpoint worker ended without returning its outcome.
    #[error("the checkpoint task ended abnormally")]
    CheckpointTask(#[source] tokio::task::JoinError),
    /// The asynchronous runtime cannot start.
    #[error("the runtime cannot start")]
    Runtime(#[source] io::Error),
}

impl ApplicationError {
    /// What the caller can do, one step a line.
    pub(crate) fn steps(&self) -> Vec<String> {
        received_remedy::of(self).unwrap_or_else(|| self.remedy().into_iter().collect())
    }

    /// The command that remedies this failure, when one does.
    ///
    /// A refusal of the derived representation of the store that reaches a command as its own failure names the lift,
    /// the operator's way out, as the refusal the maintenance API answers does.
    pub(crate) fn remedy(&self) -> Option<String> {
        match self {
            // Only a remote refusal carries a separate product instruction.
            // Local delivery failures already explain the outcome in their cause.
            Self::Call(CallFailure::Remote { remedy, .. }) => remedy.clone(),
            Self::PendingEntry(OperationError::Project(error)) if error.needs_file_review() => {
                Some(format!(
                    "close this session, then compare both versions with `precision {}` before choosing which one \
                     to keep",
                    crate::constants::RECOVER_FILES_COMMAND,
                ))
            }
            Self::PendingEntry(error) if Self::is_held_file(error) => Some(String::from(
                "close the program that holds the file: this session writes the entry then",
            )),
            Self::Project(error) if error.needs_file_review() => Some(format!(
                "compare both versions with `precision {}` before choosing which one to keep",
                crate::constants::RECOVER_FILES_COMMAND,
            )),
            Self::Project(ProjectError::Journal(error)) if error.is_store_layout_refusal() => {
                Some(precision_api::constants::STORE_LAYOUT_REMEDY.to_owned())
            }
            Self::Daemon(error) => address_remedy::of_publisher(error).map(str::to_owned),
            Self::HeldWithoutDaemon(error) => address_remedy::of_holder(error).map(str::to_owned),
            Self::Call(CallFailure::NotSent(ExchangeError::NotConnected(error))) => {
                address_remedy::of_client(error).map(str::to_owned)
            }
            _ => None,
        }
    }

    /// Whether a program that holds a file is what refused `error`.
    fn is_held_file(error: &OperationError) -> bool {
        let start: &(dyn std::error::Error + 'static) = error;
        std::iter::successors(Some(start), |&cause| cause.source())
            .filter_map(|cause| cause.downcast_ref::<io::Error>())
            .any(|error| {
                matches!(
                    FileChangeRefusal::carried_by(error),
                    Some(FileChangeRefusal::HeldOpen { .. })
                )
            })
    }
}

#[cfg(all(test, feature = "mcp"))]
mod tests {
    use std::error::Error;

    use super::ApplicationError;

    #[test]
    fn mcp_start_keeps_the_original_server_initialization_cause() {
        let pointer = Box::new(rmcp::service::ServerInitializeError::Cancelled);
        let address = std::ptr::from_ref(pointer.as_ref());
        let failure = ApplicationError::McpStart(pointer.into());
        let source = failure.source().unwrap();
        assert_eq!(
            std::ptr::from_ref(
                source
                    .downcast_ref::<rmcp::service::ServerInitializeError>()
                    .unwrap()
            ),
            address
        );
        assert!(!source.is::<Box<rmcp::service::ServerInitializeError>>());
        assert_eq!(failure.to_string(), "the MCP server cannot start");
    }
}
