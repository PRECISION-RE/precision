use std::ops::ControlFlow;

use clap::{ArgMatches, Args, Command, FromArgMatches};
use precision_binary_model::InputIdentity;
use precision_project::{OpenAuthority, ProjectError};

use crate::arguments::{GlobalArguments, Mode};
use crate::composition::{DirectSession, Opening};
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
        let ControlFlow::Continue(opening) = DirectSession::open(globals)? else {
            return Ok(ControlFlow::Break(()));
        };
        let Opening::Session(session) = opening else {
            return Err(ApplicationError::ReportNeedsDirectAccess);
        };
        let journal = session.operations().project().journal();
        match journal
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
