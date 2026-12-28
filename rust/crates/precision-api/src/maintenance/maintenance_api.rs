use std::collections::BTreeSet;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use connectrpc::{Dispatcher as _, Router};
use futures_channel::oneshot;
use precision_project::RefusedStore;
use precision_registry::OperationRegistry;
use precision_store::Store;

use super::maintenance_dispatcher::MaintenanceDispatcher;
use super::maintenance_handlers::MaintenanceHandlers;
use super::maintenance_state::MaintenanceState;
use crate::api::connect_switchable_service;
use crate::mapping::StoreLifecycleMapping;
use crate::response::BodylessRefusalService;

/// Completes when the operator's lift of the held store succeeded.
#[derive(Debug)]
pub struct LiftSignal(oneshot::Receiver<()>);

impl Future for LiftSignal {
    type Output = bool;

    /// `true` when the store was lifted, `false` when the maintenance API ended without a lift.
    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<bool> {
        Pin::new(&mut self.0)
            .poll(context)
            .map(|lifted| lifted.is_ok())
    }
}

/// The API over a store this build refuses, held by the process that serves it.
#[derive(Debug)]
pub struct MaintenanceApi<S: Store + Clone> {
    state: Arc<MaintenanceState<S>>,
    refused: BTreeSet<String>,
}

impl<S> MaintenanceApi<S>
where
    S: Store + Clone + Send + Sync + 'static,
{
    /// The API over the refused store, which the caller holds and this API takes; the signal completes at the lift.
    ///
    /// The refusal is decided here, once, from the refusal the holder met; requests answer it until the lift.
    ///
    /// Every operation of `registry` other than the store lifecycle operations is answered with the typed refusal.
    #[must_use]
    pub fn new(refused: RefusedStore<S>, registry: &OperationRegistry) -> (Self, LiftSignal) {
        let (sender, receiver) = oneshot::channel();
        let refusal = StoreLifecycleMapping::refusal(refused.refusal())
            .unwrap_or_else(|| StoreLifecycleMapping::unclassified_refusal(refused.refusal()));
        let (store, options) = refused.into_store_and_options();
        let state = Arc::new(MaintenanceState::new(store, refusal, options, sender));
        let lifecycle = Self::lifecycle_router(&state);
        let refused = registry
            .operations()
            .iter()
            .map(|operation| operation.path().trim_start_matches('/').to_owned())
            .filter(|path| lifecycle.lookup(path).is_none())
            .collect();
        (Self { state, refused }, LiftSignal(receiver))
    }

    fn lifecycle_router(state: &Arc<MaintenanceState<S>>) -> Router {
        Router::new().add_service(Arc::new(MaintenanceHandlers::new(Arc::clone(state))))
    }

    /// The state the handlers share, from which the holder shares the store to open the project over after the lift.
    #[must_use]
    pub const fn state(&self) -> &Arc<MaintenanceState<S>> {
        &self.state
    }

    /// The dispatcher that answers the lifecycle operations and refuses the others.
    #[must_use]
    pub fn dispatcher(&self) -> MaintenanceDispatcher<S> {
        MaintenanceDispatcher::new(
            Self::lifecycle_router(&self.state),
            self.refused.clone(),
            Arc::clone(&self.state),
        )
    }

    /// A maintenance target without a project request authority.
    #[must_use]
    pub fn request_target(&self) -> crate::RequestTarget {
        crate::RequestTarget::maintenance(
            Arc::new(self.dispatcher()),
            *self.state.options().bounds(),
        )
    }

    /// The Connect service a maintenance daemon serves and a direct command calls in process.
    #[must_use]
    pub fn service(&self) -> BodylessRefusalService<crate::SwitchableDispatcher> {
        let dispatcher = crate::SwitchableDispatcher::new(Arc::new(self.request_target()));
        connect_switchable_service(dispatcher, self.state.options().bounds())
    }
}
