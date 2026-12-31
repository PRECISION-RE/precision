use std::ops::ControlFlow;
use std::sync::Arc;

use precision_api::Api;
use precision_operations::{OperationError, Operations, OperationsConfig};
use precision_project::{
    OpenAttempt, OpenAuthority, OpenOptions, OpenOutcome, PreparedProjectIsolations, Project,
    ProjectError,
};
use precision_registry::OperationRegistry;
use precision_store::SharedStore;
use precision_store_redb::RedbStore;
use precision_transport::LocalTransport;
use precision_version_control::VersionControlError;
use precision_version_control_gix::GixVersionControl;

use crate::application::Application;
use crate::arguments::{GlobalArguments, OutputFormat};
use crate::error::ApplicationError;
use crate::output::{self, CheckpointNotice};

use super::maintenance_session::MaintenanceSession;
use super::{merge_driver_command, report_opening_refusals};

/// The store the binary keeps its projects in.
pub(crate) type AppStore = SharedStore<RedbStore>;

/// The version control the binary keeps its projects under.
pub(crate) type AppVersionControl = GixVersionControl;

/// The operations over a project of the binary.
pub(crate) type AppOperations = Operations<AppStore, AppVersionControl>;

/// The API over a project of the binary.
pub(crate) type AppApi = Api<AppStore, AppVersionControl>;

/// What opening the project of a command found.
pub(crate) enum Opening {
    /// The project is open for writing in this process.
    Session(DirectSession),
    /// Another process holds the project: the command becomes its client.
    Held,
    /// This build refuses the derived representation of the store; this process holds the store and serves the
    /// store lifecycle operations until the operator lifts the refusal.
    Maintenance(MaintenanceSession),
}

/// A project this process opened for writing, with the API over it.
///
/// The process is the only writer.
/// A second process that meets the store lock becomes a client.
pub(crate) struct DirectSession {
    api: AppApi,
    _open_authority: OpenAuthority,
}

impl DirectSession {
    /// Opens the project of `globals` for writing.
    ///
    /// # Errors
    ///
    /// [`ApplicationError::NotAProject`] when the directory holds no project, and the errors of opening it. A store
    /// whose derived layout this build refuses is not an error: the opening holds it for maintenance.
    pub(crate) fn open(
        globals: &GlobalArguments,
    ) -> Result<std::ops::ControlFlow<(), Opening>, ApplicationError> {
        if OpenAuthority::entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let root = globals.project.as_path();
        let std::ops::ControlFlow::Continue((connector, options, authority)) =
            Self::open_parts(globals)?
        else {
            return Ok(std::ops::ControlFlow::Break(()));
        };
        let memory = authority.memory();
        let attempt = Project::<AppStore, AppVersionControl>::prepare_open_or_hold_with_checkpoint(
            root,
            connector,
            options,
            &memory,
            &authority.opening_checkpoint(),
        );
        if OpenAuthority::entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        match attempt {
            Ok(std::ops::ControlFlow::Continue((
                OpenAttempt::Opened(OpenOutcome::Opened { project, report }),
                isolations,
            ))) => {
                report_opening_refusals(&report);
                let ready = Self::admit_prepared(globals, *project, &authority, isolations)?;
                drop(memory);
                Ok(ready.map_continue(|api| Opening::Session(Self::from_admitted(api, authority))))
            }
            Ok(std::ops::ControlFlow::Continue((
                OpenAttempt::Opened(OpenOutcome::AlreadyOpen),
                _,
            ))) => Ok(std::ops::ControlFlow::Continue(Opening::Held)),
            Ok(std::ops::ControlFlow::Continue((OpenAttempt::Refused(refused), isolations))) => {
                drop(isolations);
                drop(memory);
                MaintenanceSession::hold(refused, authority).map(|maintenance| {
                    std::ops::ControlFlow::Continue(Opening::Maintenance(maintenance))
                })
            }
            Ok(std::ops::ControlFlow::Break(())) => Ok(std::ops::ControlFlow::Break(())),
            Err(ProjectError::NotAProject { .. }) => Err(Self::not_a_project(root)),
            Err(error) => Err(error.into()),
        }
    }

    /// The connector of the version control and the options the project of `globals` opens with.
    pub(crate) fn open_parts(
        globals: &GlobalArguments,
    ) -> Result<
        std::ops::ControlFlow<(), (AppVersionControl, OpenOptions, OpenAuthority)>,
        ApplicationError,
    > {
        let root = globals.project.as_path();
        let merge_driver = merge_driver_command().map_err(|source| ApplicationError::Io {
            path: root.to_path_buf(),
            source,
        })?;
        #[cfg(feature = "fault-injection")]
        let options = crate::fault_injection::FaultInjection::options(globals, merge_driver)?;
        #[cfg(not(feature = "fault-injection"))]
        let options = OpenOptions::builder()
            .tracking_level(globals.tracking_level.into())
            .bounds(*globals.settings.bounds())
            .merge_driver_command(merge_driver)
            .build();
        let std::ops::ControlFlow::Continue(authority) = OpenAuthority::new(&options)? else {
            return Ok(std::ops::ControlFlow::Break(()));
        };
        if authority.check()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        #[cfg(feature = "fault-injection")]
        let connector = crate::fault_injection::FaultInjection::open(globals, root);
        #[cfg(not(feature = "fault-injection"))]
        let connector = GixVersionControl::open(root);
        if OpenAuthority::entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let connector = connector.map_err(|error| match error {
            VersionControlError::NotARepository { .. } => Self::not_a_project(root),
            other => ApplicationError::VersionControl(other),
        })?;
        #[cfg(feature = "fault-injection")]
        let connector = crate::fault_injection::FaultInjection::connector(globals, connector)?;
        Ok(std::ops::ControlFlow::Continue((
            connector, options, authority,
        )))
    }

    fn not_a_project(root: &std::path::Path) -> ApplicationError {
        ApplicationError::NotAProject {
            path: root.to_path_buf(),
        }
    }

    pub(super) fn from_admitted(api: AppApi, open_authority: OpenAuthority) -> Self {
        Self {
            api,
            _open_authority: open_authority,
        }
    }

    /// Admits a ready API while retaining the original isolation custody through the registry and final checkpoint.
    pub(super) fn admit_prepared(
        globals: &GlobalArguments,
        project: Project<AppStore, AppVersionControl>,
        open_authority: &OpenAuthority,
        isolations: PreparedProjectIsolations<'_>,
    ) -> Result<std::ops::ControlFlow<(), AppApi>, ApplicationError> {
        if open_authority.check()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let parts = crate::provenance::analysis_parts()?;
        let config = OperationsConfig::builder()
            .tracking_level(globals.tracking_level.into())
            .safe_mode(globals.safe_mode)
            .bounds(*globals.settings.bounds())
            .build();
        let operations = Operations::builder()
            .project(project)
            .parts(parts)
            .config(config)
            .context(open_authority.context())
            .build();
        if OpenAuthority::entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let std::ops::ControlFlow::Continue(operations) = operations? else {
            return Ok(std::ops::ControlFlow::Break(()));
        };
        let operations = Arc::new(operations);
        let api = Api::new(operations);
        let unserved = api.unserved(&OperationRegistry::embedded()?);
        if !unserved.is_empty() {
            return Err(ApplicationError::Unserved {
                operations: unserved,
            });
        }
        if open_authority.check()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        isolations
            .publish(api.operations().project().journal())
            .map_err(ProjectError::from)?;
        Ok(std::ops::ControlFlow::Continue(api))
    }

    /// The operations over the project.
    pub(crate) fn operations(&self) -> &Arc<AppOperations> {
        self.api.operations()
    }

    /// The API over the project.
    pub(crate) const fn api(&self) -> &AppApi {
        &self.api
    }

    /// Close this writer after the command has run, including failed and stopped commands.
    /// A postponement leaves the invocation's status intact. A failed checkpoint fails the invocation.
    pub(crate) async fn finish(
        self,
        result: Result<ControlFlow<()>, ApplicationError>,
        format: OutputFormat,
    ) -> Result<ControlFlow<()>, ApplicationError> {
        let checkpoint = tokio::task::spawn_blocking(move || self.operations().end_session())
            .await
            .map_err(ApplicationError::CheckpointTask)
            .and_then(|run| run.map_err(ApplicationError::Checkpoint));
        match checkpoint {
            Ok(run) => {
                if let Some(operation) = run.postponed() {
                    CheckpointNotice::Postponed(operation).report(format, &result);
                }
            }
            Err(error) => {
                let notice = match &error {
                    ApplicationError::Checkpoint(OperationError::Project(project))
                        if project.pending_entry().is_some() =>
                    {
                        CheckpointNotice::Pending
                    }
                    _ => CheckpointNotice::Failed,
                };
                notice.report(format, &result);
                if result.is_ok() {
                    return Err(error);
                }
                // The caller reports the primary failure with its own cause and remedy.
                output::failure(&Application::describe(&error));
            }
        }
        result
    }

    /// A transport that calls the handlers in this process.
    pub(crate) fn transport(&self) -> LocalTransport {
        LocalTransport::in_process(self.api.service())
    }
}

#[cfg(test)]
mod tests {
    use clap::{Args, Command, FromArgMatches};

    use super::DirectSession;
    use crate::arguments::GlobalArguments;

    #[test]
    fn prior_typed_stop_precedes_connector_preparation() {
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
                DirectSession::open(&globals),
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
