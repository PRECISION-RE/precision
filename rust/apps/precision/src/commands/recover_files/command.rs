use std::ops::ControlFlow;

use clap::{ArgMatches, Args, Command, FromArgMatches};
use precision_binary_model::InputIdentity;
use precision_project::{FileRecovery, OpenAuthority, ProjectError};

use super::choice::Choice;
use super::review::RecoveryRecord;
use crate::arguments::{GlobalArguments, Mode};
use crate::composition::{AppStore, AppVersionControl, DirectSession};
use crate::constants::RECOVER_FILES_COMMAND;
use crate::error::ApplicationError;
use crate::output;

/// Local maintenance before the project can admit an ordinary session.
#[derive(Debug, Args)]
pub(crate) struct RecoverFilesCommand {
    /// Identity returned by the inspection. A later save requires another inspection.
    #[arg(long, requires = "choice")]
    reviewed: Option<InputIdentity>,
    /// Human choice for the reviewed files. Omit both options to compare the versions.
    #[arg(long, value_enum, requires = "reviewed")]
    choice: Option<Choice>,
}

impl RecoverFilesCommand {
    /// The command deliberately has no remote invocation.
    pub(crate) fn definition() -> Command {
        Self::augment_args(Command::new(RECOVER_FILES_COMMAND)
            .about("Compare the working and recorded versions of a pending change, or apply a human choice")
            .after_help("Close any process holding the project first. Inspection prints JSON. A missing file is null, text is a string and other bytes are an array. To resolve, run again with --reviewed <id> --choice <choice>. Reopen the project to import the files you kept."))
    }

    /// Opens only the journal, under the exclusive lock used by a direct session.
    pub(crate) fn run(
        globals: &GlobalArguments,
        matches: &ArgMatches,
    ) -> Result<ControlFlow<()>, ApplicationError> {
        if OpenAuthority::entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if globals.mode == Mode::Client {
            return Err(ApplicationError::RecoveryNeedsDirectAccess);
        }
        let args = Self::from_arg_matches(matches).map_err(ApplicationError::Arguments)?;
        let ControlFlow::Continue((connector, options, authority)) =
            DirectSession::open_parts(globals)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let attempt = FileRecovery::<AppStore, AppVersionControl>::open(
            &globals.project,
            connector,
            &options,
            authority,
        );
        if OpenAuthority::entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let recovery = match attempt {
            Ok(ControlFlow::Continue(recovery)) => recovery,
            Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
            Err(ProjectError::StoreHeld { .. }) => {
                return Err(ApplicationError::RecoveryNeedsDirectAccess);
            }
            Err(error) => return Err(error.into()),
        };
        match (args.reviewed, args.choice) {
            (None, None) => {
                let pending = recovery.inspect()?;
                output::recovery(&RecoveryRecord::inspection(pending.as_ref()))?;
            }
            (Some(reviewed), Some(choice)) => {
                let kept = recovery.resolve(reviewed, choice.into(), &globals.attribution()?)?;
                output::recovery(&RecoveryRecord::Resolved {
                    reviewed,
                    kept: &kept,
                })?;
            }
            _ => return Err(ApplicationError::IncompleteRecoveryChoice),
        }
        Ok(ControlFlow::Continue(()))
    }
}
