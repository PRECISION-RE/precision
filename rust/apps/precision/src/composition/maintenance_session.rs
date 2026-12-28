use std::sync::{Arc, Mutex};

use precision_api::{
    LiftSignal, MaintenanceApi, ReadmissionFailure, ReadmissionFailureClass, SwitchableDispatcher,
};
use precision_project::{OpenAuthority, OpenOutcome, Project, RefusedStore};
use precision_registry::OperationRegistry;

use super::direct_session::{AppStore, DirectSession};
use super::readmission::Readmission;
use crate::arguments::GlobalArguments;
use crate::error::ApplicationError;

/// A store this build refuses, held by this process, with the API that serves the store lifecycle over it.
///
/// The process holds the one open store from the refusal to the opening of the project: the lift acts on the held
/// store and the project opens over it, so no other process can take the store between the two.
pub(crate) struct MaintenanceSession {
    api: MaintenanceApi<AppStore>,
    signal: Mutex<Option<LiftSignal>>,
    kind: String,
    _hold_authority: OpenAuthority,
}

impl MaintenanceSession {
    /// Holds the refused store of `refused` for maintenance.
    ///
    /// # Errors
    ///
    /// The errors of loading the operation registry.
    pub(super) fn hold(
        refused: RefusedStore<AppStore>,
        authority: OpenAuthority,
    ) -> Result<Self, ApplicationError> {
        let kind = refused
            .refusal()
            .store_layout_refusal_kind()
            .unwrap_or("store-layout")
            .to_owned();
        let (api, signal) = MaintenanceApi::new(refused, &OperationRegistry::embedded()?);
        Ok(Self {
            api,
            signal: Mutex::new(Some(signal)),
            kind,
            _hold_authority: authority,
        })
    }

    /// The stable name of the kind of refusal the store has.
    pub(crate) fn kind(&self) -> &str {
        &self.kind
    }

    pub(crate) fn request_target(&self) -> precision_api::RequestTarget {
        self.api.request_target()
    }

    /// Opens the project over the store as soon as the operator lifted the refusal, and serves it through `switchable`.
    ///
    /// `admit` receives the opened session; the dispatcher is switched to its operations before. `None` when the wait
    /// was already started: the signal of a lift can be awaited once.
    pub(crate) fn readmit_when_lifted(
        self: &Arc<Self>,
        globals: &GlobalArguments,
        switchable: SwitchableDispatcher,
        admit: impl FnOnce(DirectSession) + Send + 'static,
    ) -> Option<Readmission> {
        let signal = self
            .signal
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()?;
        let session = Arc::clone(self);
        let recorder = Arc::clone(self);
        let stopped = Arc::clone(self);
        let globals = globals.clone();
        Some(Readmission::spawn(
            signal,
            move || session.readmit(&globals),
            move |opened| {
                switchable.switch(Arc::new(opened.api().request_target()));
                crate::output::notice(
                    "the store was lifted and the project is open; serving its operations",
                );
                admit(opened);
            },
            move || stopped.api.state().record_readmission_stopped(),
            move |detail| recorder.record_unfinished(detail),
        ))
    }

    /// Opens the project over the store this session held, after the lift.
    ///
    /// The opening works on another owner of the store, so a failure releases that owner and never the store: the
    /// session keeps holding it, and every project operation hears the class of the failure. Only a project that
    /// opened takes the store over for good.
    ///
    /// # Errors
    ///
    /// The failure of the opening, kept in the state of the session with the cause it came from: the class goes to
    /// the clients, the whole chain to the process that logs it.
    pub(crate) fn readmit(
        &self,
        globals: &GlobalArguments,
    ) -> Result<std::ops::ControlFlow<(), DirectSession>, Arc<ReadmissionFailure>> {
        let state = self.api.state();
        match Self::open_over(state.share_store(), globals) {
            Ok(std::ops::ControlFlow::Continue(session)) => {
                state.release();
                Ok(std::ops::ControlFlow::Continue(session))
            }
            Ok(std::ops::ControlFlow::Break(())) => Ok(std::ops::ControlFlow::Break(())),
            Err(step) => {
                Err(state
                    .record_readmission_failure(ReadmissionFailure::new(step.class, step.error)))
            }
        }
    }

    /// Records that the opening ended without an answer, so that no request is told to retry for good.
    fn record_unfinished(&self, detail: String) -> Arc<ReadmissionFailure> {
        self.api
            .state()
            .record_readmission_failure(ReadmissionFailure::unfinished(detail))
    }

    /// The steps of the opening, each failure carrying the class of the step that raised it.
    fn open_over(
        store: Option<AppStore>,
        globals: &GlobalArguments,
    ) -> Result<std::ops::ControlFlow<(), DirectSession>, Box<FailedStep>> {
        let entry = OpenAuthority::entry()
            .map_err(|error| FailedStep::of(ReadmissionFailureClass::Preparation, error.into()))?;
        if entry.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let store = store.ok_or_else(FailedStep::held)?;
        let std::ops::ControlFlow::Continue((connector, options, authority)) =
            DirectSession::open_parts(globals)
                .map_err(|error| FailedStep::of(ReadmissionFailureClass::Preparation, error))?
        else {
            return Ok(std::ops::ControlFlow::Break(()));
        };
        let memory = authority.memory();
        let opened = Project::prepare_open_on_with_checkpoint(
            globals.project.as_path(),
            store,
            connector,
            options,
            &memory,
            &authority.opening_checkpoint(),
        );
        let entry = OpenAuthority::entry()
            .map_err(|error| FailedStep::of(ReadmissionFailureClass::Project, error.into()))?;
        if entry.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let opened = opened
            .map_err(|error| FailedStep::of(ReadmissionFailureClass::Project, error.into()))?;
        match opened {
            std::ops::ControlFlow::Continue((
                OpenOutcome::Opened { project, report },
                isolations,
            )) => {
                super::report_opening_refusals(&report);
                let ready =
                    DirectSession::admit_prepared(globals, *project, &authority, isolations)
                        .map_err(|error| FailedStep::of(ReadmissionFailureClass::Session, error))?;
                drop(memory);
                Ok(ready.map_continue(|api| DirectSession::from_admitted(api, authority)))
            }
            std::ops::ControlFlow::Continue((OpenOutcome::AlreadyOpen, _)) => {
                Err(FailedStep::held())
            }
            std::ops::ControlFlow::Break(()) => Ok(std::ops::ControlFlow::Break(())),
        }
    }
}

/// The failure of one step of the opening, with the class of the step.
#[derive(Debug)]
struct FailedStep {
    class: ReadmissionFailureClass,
    error: ApplicationError,
}

impl FailedStep {
    fn of(class: ReadmissionFailureClass, error: ApplicationError) -> Box<Self> {
        Box::new(Self { class, error })
    }

    /// The store was already released, or another opening took the project.
    fn held() -> Box<Self> {
        Self::of(
            ReadmissionFailureClass::StoreHeld,
            ApplicationError::ProjectHeld,
        )
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use clap::{Args, Command, FromArgMatches};
    use precision_api::ReadmissionFailureClass;
    use precision_store::Store;

    use super::MaintenanceSession;
    use crate::arguments::GlobalArguments;
    use crate::composition::direct_session::AppStore;

    fn globals(project: &Path) -> GlobalArguments {
        let matches = GlobalArguments::augment_args(Command::new("precision")).get_matches_from([
            "precision".as_ref(),
            "--project".as_ref(),
            project.as_os_str(),
        ]);
        GlobalArguments::from_arg_matches(&matches).unwrap()
    }

    #[test]
    fn each_step_of_the_opening_fails_with_its_own_class() {
        let directory = tempfile::tempdir().unwrap();
        let store = AppStore::open(&directory.path().join("state.redb")).unwrap();

        let preparation = MaintenanceSession::open_over(Some(store), &globals(directory.path()));
        let released = MaintenanceSession::open_over(None, &globals(directory.path()));

        assert!(
            matches!(preparation, Err(ref step) if step.class == ReadmissionFailureClass::Preparation),
            "a directory that is no repository fails the preparation: {:?}",
            preparation.err().map(|step| step.class)
        );
        assert!(
            matches!(released, Err(ref step) if step.class == ReadmissionFailureClass::StoreHeld),
            "a store already released is held by the project: {:?}",
            released.err().map(|step| step.class)
        );
    }
}
