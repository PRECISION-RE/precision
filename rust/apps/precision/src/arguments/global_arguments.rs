use std::path::PathBuf;

use clap::Args;
use precision_attribution::{
    AttributionRecord, AuthorName, ClientName, DecisionOrigin, LlmParticipation, ModelName,
};
use precision_transport::EndpointDirectory;

use super::decision_origin_argument::DecisionOriginArgument;
use super::mode::Mode;
use super::output_format::OutputFormat;
use super::tracking_level_argument::TrackingLevelArgument;
use crate::configuration::{LogLevel, Settings};
use crate::error::ApplicationError;

/// The options every command of the binary takes, each with its environment variant.
#[derive(Debug, Clone, Args)]
pub(crate) struct GlobalArguments {
    /// Directory of the project.
    #[arg(long, global = true, env = "PRECISION_PROJECT", default_value = ".")]
    pub project: PathBuf,
    /// How a command reaches the project.
    #[arg(
        long,
        global = true,
        env = "PRECISION_MODE",
        value_enum,
        default_value_t = Mode::Auto
    )]
    pub mode: Mode,
    /// Name of the client that makes the changes, recorded with them.
    #[arg(long, global = true, env = "PRECISION_CLIENT", default_value = "cli")]
    pub client: String,
    /// Author the client acts for, recorded with the changes.
    #[arg(
        long,
        global = true,
        env = "PRECISION_AUTHOR",
        default_value = "operator"
    )]
    pub author: String,
    /// Model of the language model that takes part, recorded with the changes.
    #[arg(long, global = true, env = "PRECISION_MODEL")]
    pub model: Option<String>,
    /// Who takes the decisions this process makes.
    #[arg(
        long,
        global = true,
        env = "PRECISION_DECISION_ORIGIN",
        value_enum,
        default_value_t = DecisionOriginArgument::Human
    )]
    pub decision_origin: DecisionOriginArgument,
    /// How much of the attribution of a change the project keeps.
    #[arg(
        long,
        global = true,
        env = "PRECISION_TRACKING_LEVEL",
        value_enum,
        default_value_t = TrackingLevelArgument::Complete
    )]
    pub tracking_level: TrackingLevelArgument,
    /// Start the passes in safe mode: built-in passes only, none that nobody asked for.
    #[arg(long, global = true, env = "PRECISION_SAFE_MODE")]
    pub safe_mode: bool,
    /// How the answer of an operation is shown.
    ///
    /// With json, a failed or postponed local checkpoint also writes a sessionCheckpoint
    /// notice to stderr. Its command field describes processing before that checkpoint.
    /// Check the exit status even when stdout contains an answer.
    #[arg(
        long,
        global = true,
        env = "PRECISION_OUTPUT",
        value_enum,
        default_value_t = OutputFormat::Text
    )]
    pub output: OutputFormat,
    /// How much the binary logs on its error output.
    #[arg(long, global = true, env = "PRECISION_LOG_LEVEL", value_enum)]
    pub log_level: Option<LogLevel>,
    /// The configuration file of the user, in place of the one in the configuration directory.
    #[arg(long, global = true, env = "PRECISION_CONFIG_FILE")]
    pub config_file: Option<PathBuf>,
    /// What the layers of the configuration give, filled in after the command line is read.
    #[arg(skip)]
    pub settings: Settings,
    /// Folder a daemon publishes its address under, in a private folder of its own for each project.
    /// The commands and the MCP server of a project take the same one.
    /// On Unix no other account may enter it.
    /// Defaults to a private location of the user.
    #[arg(long, global = true, env = "PRECISION_ENDPOINT_DIRECTORY")]
    pub endpoint_directory: Option<PathBuf>,
    /// Aborts the process at the cut point of this name, to test the recovery.
    #[cfg(feature = "fault-injection")]
    #[arg(
        long,
        global = true,
        hide = true,
        env = "PRECISION_FAULT_INJECTION_CUT_POINT"
    )]
    pub fault_injection_cut_point: Option<String>,
    /// Takes the owner of the repository to be another account, which a test cannot be.
    #[cfg(feature = "fault-injection")]
    #[arg(
        long,
        global = true,
        hide = true,
        env = "PRECISION_FAULT_INJECTION_FOREIGN_OWNER"
    )]
    pub fault_injection_foreign_owner: bool,
}

impl GlobalArguments {
    /// The folder where a daemon of the project publishes its endpoint.
    ///
    /// # Errors
    ///
    /// [`ApplicationError::Daemon`] when the private location or canonical project path cannot be resolved.
    pub(crate) fn endpoint_directory(&self) -> Result<EndpointDirectory, ApplicationError> {
        match &self.endpoint_directory {
            Some(path) => Ok(EndpointDirectory::chosen(path, &self.project)?),
            None => Ok(EndpointDirectory::of_project(&self.project)?),
        }
    }

    /// The attribution record of a surface that has defaults of its own: `client` and `origin` stand for the
    /// options the command line leaves at their default.
    ///
    /// # Errors
    ///
    /// The errors of [`GlobalArguments::attribution`].
    #[cfg(feature = "mcp")]
    pub(crate) fn attribution_defaulting(
        &self,
        matches: &clap::ArgMatches,
        client: &str,
        origin: DecisionOriginArgument,
    ) -> Result<AttributionRecord, ApplicationError> {
        let stated = |name: &str| {
            !matches!(
                matches.value_source(name),
                Some(clap::parser::ValueSource::DefaultValue) | None
            )
        };
        let mut globals = self.clone();
        if !stated("client") {
            client.clone_into(&mut globals.client);
        }
        if !stated("decision_origin") {
            globals.decision_origin = origin;
        }
        globals.attribution()
    }

    /// The attribution record of the changes this process makes.
    ///
    /// # Errors
    ///
    /// [`ApplicationError::ClientRefused`] when the client is refused.
    /// [`ApplicationError::AuthorRefused`] when the author is refused.
    /// [`ApplicationError::ModelRefused`] when the model is refused.
    pub(crate) fn attribution(&self) -> Result<AttributionRecord, ApplicationError> {
        let client = ClientName::new(&self.client).map_err(ApplicationError::ClientRefused)?;
        let author = AuthorName::new(&self.author).map_err(ApplicationError::AuthorRefused)?;
        let model = self
            .model
            .as_deref()
            .map(|text| ModelName::new(text).map_err(ApplicationError::ModelRefused))
            .transpose()?;
        let origin = DecisionOrigin::from(self.decision_origin);
        let record = AttributionRecord::builder().client(client).author(author);
        Ok(match (model, origin) {
            (None, DecisionOrigin::Human) => record.build(),
            (model, origin) => record.llm(LlmParticipation::new(model, origin)).build(),
        })
    }
}
