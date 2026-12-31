use std::ops::ControlFlow;

use clap::{ArgMatches, Args, Command, FromArgMatches};
use precision_binary_model::InputIdentity;
use precision_project::{OpenAuthority, OpenOutcome, Project, ProjectError};

use crate::arguments::{GlobalArguments, Mode};
use crate::composition::{AppStore, AppVersionControl, DirectSession, report_opening_refusals};
use crate::constants::DISCARD_REPORT_COMMAND;
use crate::error::ApplicationError;
use crate::output;

/// Local maintenance of one regenerable analysis result.
#[derive(Debug, Args)]
pub(crate) struct DiscardReportCommand {
    /// Publication identifier from the report refusal.
    #[arg(long)]
    publication: InputIdentity,
    /// Digest of the bytes that were refused.
    #[arg(long)]
    content: InputIdentity,
}

impl DiscardReportCommand {
    pub(crate) fn definition() -> Command {
        Self::augment_args(Command::new(DISCARD_REPORT_COMMAND)
            .about("Remove one refused analysis report if its publication and content still match")
            .after_help("Close the project daemon first. Use both identities from the same refusal. Run analyze-static again with the same input and options to store a new report."))
    }

    /// The command deliberately has no remote invocation.
    /// It opens the project alone, without the analysis: a store this build refuses is told with its own remedy.
    pub(crate) fn run(
        globals: &GlobalArguments,
        matches: &ArgMatches,
    ) -> Result<ControlFlow<()>, ApplicationError> {
        if OpenAuthority::entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if globals.mode == Mode::Client {
            return Err(ApplicationError::ReportNeedsDirectAccess);
        }
        let args = Self::from_arg_matches(matches).map_err(ApplicationError::Arguments)?;
        let ControlFlow::Continue((connector, options, authority)) =
            DirectSession::open_parts(globals)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let memory = authority.memory();
        let attempt = Project::<AppStore, AppVersionControl>::open_with_checkpoint(
            &globals.project,
            connector,
            options,
            &memory,
            &authority.opening_checkpoint(),
        );
        if OpenAuthority::entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let project = match attempt {
            Ok(ControlFlow::Continue(OpenOutcome::Opened { project, report })) => {
                report_opening_refusals(&report);
                project
            }
            Ok(ControlFlow::Continue(OpenOutcome::AlreadyOpen)) => {
                return Err(ApplicationError::ReportNeedsDirectAccess);
            }
            Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
            Err(ProjectError::NotAProject { .. }) => {
                return Err(ApplicationError::NotAProject {
                    path: globals.project.clone(),
                });
            }
            Err(error) => return Err(error.into()),
        };
        match project
            .journal()
            .discard_cached_result(args.publication, args.content)
            .map_err(ProjectError::Journal)?
        {
            ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
            ControlFlow::Continue(false) => Err(ApplicationError::ReportChanged),
            ControlFlow::Continue(true) => {
                output::recovery(&serde_json::json!({
                    "discarded": args.publication,
                    "content": args.content,
                }))?;
                Ok(ControlFlow::Continue(()))
            }
        }
    }
}
