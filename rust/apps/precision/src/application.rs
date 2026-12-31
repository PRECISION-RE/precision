use std::error::Error;
use std::iter::successors;
use std::process::ExitCode;

use clap::{ArgMatches, Args, Command, FromArgMatches};
use precision_build_provenance::constants::BUILD_IDENTITY_COMMAND;
use precision_command_line::CommandTree;
use precision_contract_projection::{CliModel, DescriptorModel};

use crate::arguments::GlobalArguments;
#[cfg(feature = "mcp")]
use crate::commands::McpCommand;
use crate::commands::{
    DaemonCommand, DiscardReportCommand, InitCommand, MergeDriverCommand, OperationCommand,
    RecoverFilesCommand,
};
use crate::configuration::{BoundArguments, Settings};
#[cfg(feature = "mcp")]
use crate::constants::MCP_COMMAND;
use crate::constants::{
    BINARY_NAME, DAEMON_COMMAND, DISCARD_REPORT_COMMAND, EXIT_FAILURE_CODE, INIT_COMMAND,
    MERGE_DRIVER_COMMAND, RECOVER_FILES_COMMAND, VERSION,
};
use crate::error::ApplicationError;
use crate::logging::Logging;
use crate::output::{self, Report};

/// The binary: it reads its command line, runs the command and turns the outcome into an exit status.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Application;

impl Application {
    /// Runs the command of the command line of this process.
    pub(crate) fn run() -> ExitCode {
        match Self::execute() {
            Ok(code) => code,
            Err(error) => {
                output::failure(&Self::describe(&error));
                ExitCode::from(EXIT_FAILURE_CODE)
            }
        }
    }

    fn execute() -> Result<ExitCode, ApplicationError> {
        let model = DescriptorModel::from_bytes(precision_contract::DESCRIPTOR_SET)?;
        let tree = CommandTree::new(CliModel::of(&model)?);
        let matches = Self::root(&tree).get_matches();
        let Some((name, sub_matches)) = matches.subcommand() else {
            return Ok(ExitCode::SUCCESS);
        };
        if name == BUILD_IDENTITY_COMMAND {
            crate::provenance::write_identity()?;
            return Ok(ExitCode::SUCCESS);
        }
        if name == MERGE_DRIVER_COMMAND {
            return Ok(MergeDriverCommand::run(
                Self::globals(sub_matches),
                sub_matches,
            ));
        }
        let globals = Self::globals(sub_matches)?;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(ApplicationError::Runtime)?;
        match runtime.block_on(Self::dispatch(&globals, &tree, name, sub_matches))? {
            std::ops::ControlFlow::Continue(()) => Ok(ExitCode::SUCCESS),
            std::ops::ControlFlow::Break(()) => {
                output::failure("the operation stopped before completion");
                Ok(ExitCode::from(EXIT_FAILURE_CODE))
            }
        }
    }

    /// The global options of the command line, with the settings resolved and the logging installed.
    fn globals(matches: &ArgMatches) -> Result<GlobalArguments, ApplicationError> {
        let mut globals =
            GlobalArguments::from_arg_matches(matches).map_err(ApplicationError::Arguments)?;
        globals.settings =
            Settings::resolve(matches, globals.log_level, globals.config_file.as_deref())?;
        Logging::install(globals.settings.log_level())?;
        globals.settings.warn_response_size_advisories();
        tracing::debug!(settings = ?globals.settings, "the configuration is resolved");
        Ok(globals)
    }

    async fn dispatch(
        globals: &GlobalArguments,
        tree: &CommandTree,
        name: &str,
        matches: &ArgMatches,
    ) -> Result<std::ops::ControlFlow<()>, ApplicationError> {
        match name {
            INIT_COMMAND => InitCommand::run(globals),
            DISCARD_REPORT_COMMAND => DiscardReportCommand::run(globals, matches),
            RECOVER_FILES_COMMAND => RecoverFilesCommand::run(globals, matches),
            DAEMON_COMMAND => DaemonCommand::run(globals, matches).await,
            #[cfg(feature = "mcp")]
            MCP_COMMAND => McpCommand::run(globals, matches).await,
            operation => OperationCommand::run(globals, tree, operation, matches).await,
        }
    }

    /// The command line: the options every command takes, the commands of the operations and the own ones.
    fn root(tree: &CommandTree) -> Command {
        let root = GlobalArguments::augment_args(Command::new(BINARY_NAME))
            .args(BoundArguments::definitions())
            .version(VERSION)
            .about("Precision: understand and rewrite a program through the claims about it")
            .subcommand_required(true)
            .arg_required_else_help(true)
            .subcommands(tree.subcommands())
            .subcommand(InitCommand::definition())
            .subcommand(RecoverFilesCommand::definition())
            .subcommand(DiscardReportCommand::definition())
            .subcommand(DaemonCommand::definition())
            .subcommand(MergeDriverCommand::definition());
        let root = root.subcommand(crate::provenance::definition());
        #[cfg(feature = "mcp")]
        let root = root.subcommand(McpCommand::definition());
        root
    }

    /// The message of `error` with the chain of its causes, one per line.
    pub(crate) fn describe(error: &ApplicationError) -> Report {
        let mut lines = vec![format!("error: {error}")];
        for cause in successors(error.source(), |cause| (*cause).source()) {
            let text = cause.to_string();
            // The reader of a configuration and that of a command line draw their answer on several lines, and
            // quote what the user wrote himself; every other cause stays on one line.
            if cause.is::<toml::de::Error>() || cause.is::<clap::Error>() {
                let mut drawn = text.trim_end().split('\n');
                lines.extend(drawn.next().map(|line| format!("  caused by: {line}")));
                lines.extend(drawn.map(|line| format!("    {line}")));
            } else {
                lines.push(format!("  caused by: {text}"));
            }
        }
        if let Some(remedy) = error.remedy() {
            // A remedy of several steps gives each one its line.
            let mut steps = remedy.split('\n');
            lines.extend(steps.next().map(|step| format!("  remedy: {step}")));
            lines.extend(steps.map(|step| format!("    {step}")));
        }
        Report::new(lines)
    }
}
