use std::ops::ControlFlow;
use std::sync::{Arc, Mutex};

use precision_api::{
    BodylessRefusalService, CallFailure, SwitchableDispatcher, connect_switchable_service,
};
use precision_transport::{EndpointClient, ExchangeError, LocalTransport};

use super::AppOperations;
use super::direct_session::{DirectSession, Opening};
use super::maintenance_session::MaintenanceSession;
use super::readmission::Readmission;
use crate::arguments::{GlobalArguments, Mode, OutputFormat};
use crate::error::ApplicationError;

/// The operations of the project a maintenance access opened after its own lift, kept to end their session.
type Admitted = Arc<Mutex<Option<DirectSession>>>;

/// The refused store a command holds while it runs, and the opening of the project over it after a lift.
struct Maintained {
    /// Keeps the refused store held until the command ends.
    session: Arc<MaintenanceSession>,
    service: BodylessRefusalService<SwitchableDispatcher>,
    readmission: Option<Readmission>,
    admitted: Admitted,
}

/// How a command reached the project: through a session of its own, or through the daemon that holds the project.
pub(crate) struct Access {
    transport: LocalTransport,
    session: Option<DirectSession>,
    maintained: Option<Maintained>,
}

impl Access {
    /// Reaches the project according to the selected access mode.
    ///
    /// Automatic mode opens the project directly when no other writer holds it.
    /// Otherwise it connects to that writer's daemon.
    ///
    /// # Errors
    ///
    /// [`ApplicationError::ProjectHeld`] when direct mode meets another writer.
    /// [`ApplicationError::HeldWithoutDaemon`] when automatic fallback cannot reach that writer's daemon.
    /// [`ApplicationError::Call`] with [`CallFailure::NotSent`] when explicit client mode cannot connect.
    /// Project-opening errors propagate.
    pub(crate) async fn obtain(
        globals: &GlobalArguments,
    ) -> Result<std::ops::ControlFlow<(), Self>, ApplicationError> {
        if precision_project::OpenAuthority::entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        match globals.mode {
            Mode::Client => Self::client_checked(globals)
                .await
                .map_err(|error| match error {
                    ApplicationError::Daemon(source) => ApplicationError::Call(
                        CallFailure::NotSent(ExchangeError::NotConnected(Arc::new(source))),
                    ),
                    other => other,
                }),
            Mode::Direct => Self::writer(globals),
            Mode::Auto => match Self::direct(globals)? {
                std::ops::ControlFlow::Continue(Some(access)) => {
                    Ok(std::ops::ControlFlow::Continue(access))
                }
                std::ops::ControlFlow::Continue(None) => Self::client_checked(globals)
                    .await
                    .map_err(|error| match error {
                        ApplicationError::Daemon(source) => {
                            ApplicationError::HeldWithoutDaemon(source)
                        }
                        other => other,
                    }),
                std::ops::ControlFlow::Break(()) => Ok(std::ops::ControlFlow::Break(())),
            },
        }
    }

    /// Open the local writer without ever forwarding to an existing daemon.
    pub(crate) fn writer(
        globals: &GlobalArguments,
    ) -> Result<ControlFlow<(), Self>, ApplicationError> {
        match Self::direct(globals)? {
            ControlFlow::Continue(Some(access)) => Ok(ControlFlow::Continue(access)),
            ControlFlow::Continue(None) => Err(ApplicationError::ProjectHeld),
            ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
        }
    }

    async fn client_checked(
        globals: &GlobalArguments,
    ) -> Result<std::ops::ControlFlow<(), Self>, ApplicationError> {
        let result = Self::client(globals).await;
        if precision_project::OpenAuthority::entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        result.map(std::ops::ControlFlow::Continue)
    }

    fn direct(
        globals: &GlobalArguments,
    ) -> Result<std::ops::ControlFlow<(), Option<Self>>, ApplicationError> {
        let std::ops::ControlFlow::Continue(opening) = DirectSession::open(globals)? else {
            return Ok(std::ops::ControlFlow::Break(()));
        };
        Ok(std::ops::ControlFlow::Continue(match opening {
            Opening::Session(session) => Some(Self {
                transport: session.transport(),
                session: Some(session),
                maintained: None,
            }),
            Opening::Held => None,
            Opening::Maintenance(maintenance) => Some(Self::maintained(globals, maintenance)),
        }))
    }

    /// The access over a refused store this process holds.
    ///
    /// The calls go through a dispatcher that serves the store lifecycle until the operator lifts the refusal in this
    /// very session; the project then opens over the held store and the dispatcher switches to it, so the calls that
    /// follow the lift are served, as a daemon serves them.
    fn maintained(globals: &GlobalArguments, maintenance: MaintenanceSession) -> Self {
        let maintenance = Arc::new(maintenance);
        let switchable = SwitchableDispatcher::new(Arc::new(maintenance.request_target()));
        let admitted = Admitted::default();
        let sink = Arc::clone(&admitted);
        let readmission =
            maintenance.readmit_when_lifted(globals, switchable.clone(), move |opened| {
                *sink
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(opened);
            });
        let service = connect_switchable_service(switchable, globals.settings.bounds());
        Self {
            transport: LocalTransport::in_process(service.clone()),
            session: None,
            maintained: Some(Maintained {
                session: maintenance,
                service,
                readmission,
                admitted,
            }),
        }
    }

    async fn client(globals: &GlobalArguments) -> Result<Self, ApplicationError> {
        let directory = globals.endpoint_directory()?;
        let transport = EndpointClient::connect(&directory).await?;
        Ok(Self {
            transport,
            session: None,
            maintained: None,
        })
    }

    /// A client never republishes its daemon. In maintenance, both routes follow the same lift.
    pub(crate) fn local_service(&self) -> Option<BodylessRefusalService<SwitchableDispatcher>> {
        match &self.session {
            Some(session) => Some(session.api().service()),
            None => self.maintained.as_ref().map(|held| held.service.clone()),
        }
    }

    pub(crate) fn refusal_kind(&self) -> Option<&str> {
        self.maintained.as_ref().map(|held| held.session.kind())
    }

    /// The current local writer, including one admitted since the last checkpoint tick.
    pub(crate) fn operations(&self) -> Option<Arc<AppOperations>> {
        if let Some(session) = &self.session {
            return Some(Arc::clone(session.operations()));
        }
        let held = self.maintained.as_ref()?;
        let admitted = held
            .admitted
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        admitted
            .as_ref()
            .map(|session| Arc::clone(session.operations()))
    }

    /// The transport the command sends its requests over.
    pub(crate) const fn transport(&self) -> &LocalTransport {
        &self.transport
    }

    /// End the local session even if the command failed. A daemon client has no checkpoint of its own.
    ///
    /// An opening of the project after a lift of this access is joined first, so its session is ended in order.
    ///
    /// # Errors
    ///
    /// Preserve the command error if both the command and its checkpoint failed.
    pub(crate) async fn end(
        self,
        result: Result<ControlFlow<()>, ApplicationError>,
        format: OutputFormat,
    ) -> Result<ControlFlow<()>, ApplicationError> {
        let mut session = self.session;
        if let Some(Maintained {
            readmission,
            admitted,
            ..
        }) = self.maintained
        {
            if let Some(readmission) = readmission {
                readmission.finish().await;
            }
            session = admitted
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take();
        }
        match session {
            Some(session) => session.finish(result, format).await,
            None => result,
        }
    }
}
