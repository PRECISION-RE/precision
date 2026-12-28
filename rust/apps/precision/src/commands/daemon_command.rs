use std::ops::ControlFlow;

use clap::{ArgMatches, Command};

use super::shared_project::SharedProject;
use crate::arguments::GlobalArguments;
use crate::composition::Access;
use crate::constants::DAEMON_COMMAND;
use crate::error::ApplicationError;
use crate::output;
use crate::startup_line::StartupLine;

/// The command that runs the daemon: the project held for writing, the operations served over the local endpoint.
///
/// A start that fails exits with a nonzero status. The daemon checkpoints the changes that are due while it runs
/// and the ones left when it stops.
///
/// A project whose derived representation the build refuses is not a failed start: the daemon holds the store, binds,
/// and serves the store lifecycle operations and the typed refusal of every other operation until the operator lifts
/// the refusal. It then opens the project over the store it held and serves the project operations on the same
/// endpoint, without a restart and without ever releasing the store.
#[derive(Debug, Clone, Copy)]
pub(crate) struct DaemonCommand;

impl DaemonCommand {
    /// The definition of the command.
    pub(crate) fn definition() -> Command {
        Command::new(DAEMON_COMMAND)
            .about("Serve the operations of the project over the local endpoint")
    }

    /// Runs the daemon until the process is interrupted.
    pub(crate) async fn run(
        globals: &GlobalArguments,
        matches: &ArgMatches,
    ) -> Result<std::ops::ControlFlow<()>, ApplicationError> {
        if precision_project::OpenAuthority::entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let ControlFlow::Continue(access) = Access::writer(globals)? else {
            return Ok(ControlFlow::Break(()));
        };
        let outcome = Self::serve(&access, globals, matches)
            .await
            .map(|()| ControlFlow::Continue(()));
        access.end(outcome, globals.output).await
    }

    async fn serve(
        access: &Access,
        globals: &GlobalArguments,
        matches: &ArgMatches,
    ) -> Result<(), ApplicationError> {
        let local = SharedProject::bind(access, globals)?.ok_or(ApplicationError::ProjectHeld)?;
        let detail = access.refusal_kind().map_or_else(String::new, |kind| format!(
            ", the store is refused ({kind}) and only its lifecycle operations are served until it is lifted"
        ));
        let record = local.endpoint.record();
        output::line(&StartupLine::of(
            DAEMON_COMMAND,
            &format!(
                "serving {} on {} as {}{detail}",
                globals.project.display(),
                record.name(),
                record.account()
            ),
            matches,
            &globals.settings,
        ));
        local
            .serve_until(async {
                tokio::signal::ctrl_c().await.ok();
            })
            .await
    }
}
