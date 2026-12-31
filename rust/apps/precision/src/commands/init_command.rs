use std::fs;

use clap::Command;
use precision_project::{OpenAuthority, OpenOptions, OpenOutcome, Project};
use precision_project_format::constants::LOCAL_STATE_DIRECTORY;
#[cfg(not(feature = "fault-injection"))]
use precision_version_control_gix::GixVersionControl;
use precision_version_control_gix::RepositorySetup;

use crate::arguments::GlobalArguments;
use crate::composition::{
    AppStore, AppVersionControl, merge_driver_command, report_opening_refusals,
};
use crate::constants::INIT_COMMAND;
use crate::error::ApplicationError;
use crate::output;

/// The command that makes a directory a Precision project.
///
/// It creates the git repository when there is none, adds to it the ignore and attribute lines of the project tree
/// and registers this binary as the merge driver of the project files, then creates the project.
#[derive(Debug, Clone, Copy)]
pub(crate) struct InitCommand;

impl InitCommand {
    /// The definition of the command.
    pub(crate) fn definition() -> Command {
        Command::new(INIT_COMMAND).about("Make the directory of the project a Precision project")
    }

    /// Initialises the project of `globals`.
    pub(crate) fn run(
        globals: &GlobalArguments,
    ) -> Result<std::ops::ControlFlow<()>, ApplicationError> {
        if OpenAuthority::entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let io_error = |source| ApplicationError::Io {
            path: globals.project.clone(),
            source,
        };
        let command = merge_driver_command().map_err(io_error)?;
        let options = OpenOptions::builder()
            .create(true)
            .tracking_level(globals.tracking_level.into())
            .bounds(*globals.settings.bounds())
            .merge_driver_command(command.clone())
            .build();
        let std::ops::ControlFlow::Continue(authority) = OpenAuthority::new(&options)? else {
            return Ok(std::ops::ControlFlow::Break(()));
        };
        if authority.check()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        fs::create_dir_all(&globals.project).map_err(io_error)?;
        let setup = RepositorySetup::new(command, LOCAL_STATE_DIRECTORY);
        #[cfg(feature = "fault-injection")]
        let connector =
            crate::fault_injection::FaultInjection::initialize(globals, &globals.project, &setup)?;
        #[cfg(not(feature = "fault-injection"))]
        let connector = GixVersionControl::initialize(&globals.project, &setup)?;
        let memory = authority.memory();
        let std::ops::ControlFlow::Continue(opened) =
            Project::<AppStore, AppVersionControl>::open_with_checkpoint(
                &globals.project,
                connector,
                options,
                &memory,
                &authority.opening_checkpoint(),
            )?
        else {
            return Ok(std::ops::ControlFlow::Break(()));
        };
        match opened {
            OpenOutcome::Opened { project, report } => {
                report_opening_refusals(&report);
                let created = report.created();
                drop(project);
                output::line(&format!(
                    "{} the project at {}",
                    if created { "initialised" } else { "found" },
                    globals.project.display()
                ));
                Ok(std::ops::ControlFlow::Continue(()))
            }
            OpenOutcome::AlreadyOpen => Err(ApplicationError::ProjectHeld),
        }
    }
}

#[cfg(test)]
mod tests {
    use clap::{Args, Command, FromArgMatches};

    use super::InitCommand;
    use crate::arguments::GlobalArguments;

    #[test]
    fn prior_typed_stop_precedes_initialization_preparation() {
        let directory = tempfile::tempdir().unwrap();
        let missing = directory.path().join("missing");
        let matches = GlobalArguments::augment_args(Command::new("precision")).get_matches_from([
            "precision".as_ref(),
            "--project".as_ref(),
            missing.as_os_str(),
        ]);
        let globals = GlobalArguments::from_arg_matches(&matches).unwrap();
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            assert!(matches!(
                InitCommand::run(&globals),
                Ok(std::ops::ControlFlow::Break(()))
            ));
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source))
            if source.kind() == std::io::ErrorKind::Interrupted)
        );
        assert!(!missing.exists());
    }
}
