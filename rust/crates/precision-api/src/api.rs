use std::sync::Arc;

use connectrpc::{ConnectRpcService, Dispatcher, Limits, Router};
use precision_operations::Operations;
use precision_registry::OperationRegistry;
use precision_resource_bounds::ResourceBound;
use precision_resource_bounds::ResourceBounds;
use precision_store::Store;
use precision_version_control::VersionControl;

use crate::api_dispatcher::ApiDispatcher;
use crate::response::BodylessRefusalService;
use crate::services::{
    AnalysisHandlers, AnnotationHandlers, ApiState, ProjectHandlers, QueryHandlers,
    StoreLifecycleHandlers, TaskHandlers,
};
use crate::tasks::TaskRuntime;

/// The Connect service over `dispatcher`, with the request and decode limits of `bounds`.
pub fn connect_service<D: Dispatcher>(
    dispatcher: D,
    bounds: &ResourceBounds,
) -> BodylessRefusalService<D> {
    BodylessRefusalService::new(
        ConnectRpcService::new(dispatcher).with_limits(request_limits(bounds)),
        bounds.limit(ResourceBound::ApiResponseSize),
    )
}

pub(crate) fn request_limits(bounds: &ResourceBounds) -> Limits {
    let request_size =
        usize::try_from(bounds.limit(ResourceBound::ApiRequestSize)).unwrap_or(usize::MAX);
    let decode_memory =
        usize::try_from(bounds.limit(ResourceBound::ApiDecodeMemory)).unwrap_or(usize::MAX);
    Limits::default()
        .with_max_request_body_size(request_size)
        .with_max_message_size(request_size)
        .with_element_memory_limit(decode_memory)
}

/// Serves each request on the target selected when that request arrives.
#[must_use]
pub fn connect_switchable_service(
    dispatcher: crate::SwitchableDispatcher,
    bounds: &ResourceBounds,
) -> BodylessRefusalService<crate::SwitchableDispatcher> {
    connect_service(dispatcher.clone(), bounds).with_switchable(dispatcher)
}

/// The Connect API of the daemon over the operations of one project.
///
/// One handler set serves every surface: the daemon serves it over its endpoint, a direct command calls it in
/// process, and the MCP adapter reaches it through the same transport, so every answer comes from one codec and
/// one implementation.
#[derive(Debug)]
pub struct Api<S: Store, V: VersionControl> {
    state: Arc<ApiState<S, V>>,
}

impl<S, V> Api<S, V>
where
    S: Store + Send + Sync + 'static,
    V: VersionControl + 'static,
{
    /// The API over `operations`.
    #[must_use]
    pub fn new(operations: Arc<Operations<S, V>>) -> Self {
        Self {
            state: Arc::new(ApiState::new(operations)),
        }
    }

    /// The state the handlers share: the operations and the runtime of the long operations.
    #[must_use]
    pub const fn state(&self) -> &Arc<ApiState<S, V>> {
        &self.state
    }

    /// The operations behind the handlers.
    #[must_use]
    pub fn operations(&self) -> &Arc<Operations<S, V>> {
        self.state.operations()
    }

    /// The runtime of the long operations.
    #[must_use]
    pub fn tasks(&self) -> &TaskRuntime {
        self.state.tasks()
    }

    /// The router of the built-in services, registered through the generated `add_service` path.
    #[must_use]
    pub fn router(&self) -> Router {
        Router::new()
            .add_service(Arc::new(TaskHandlers::new(Arc::clone(&self.state))))
            .add_service(Arc::new(AnalysisHandlers::new(Arc::clone(&self.state))))
            .add_service(Arc::new(crate::services::NativeAnalysisHandlers::new(
                Arc::clone(&self.state),
            )))
            .add_service(Arc::new(AnnotationHandlers::new(Arc::clone(&self.state))))
            .add_service(Arc::new(ProjectHandlers::new(Arc::clone(&self.state))))
            .add_service(Arc::new(QueryHandlers::new(Arc::clone(&self.state))))
            .add_service(Arc::new(StoreLifecycleHandlers))
    }

    /// The dispatcher of the daemon: the built-in services, to which extensions can contribute.
    #[must_use]
    pub fn dispatcher(&self) -> ApiDispatcher {
        ApiDispatcher::new(self.router()).following(self.tasks().clone())
    }

    /// A request target paired with the operations that own its authority.
    #[must_use]
    pub fn request_target(&self) -> crate::RequestTarget {
        crate::RequestTarget::project(Arc::new(self.dispatcher()), Arc::clone(self.operations()))
    }

    /// The Connect service the daemon serves and the direct commands call in process.
    #[must_use]
    pub fn service(&self) -> BodylessRefusalService<crate::SwitchableDispatcher> {
        let dispatcher = crate::SwitchableDispatcher::new(Arc::new(self.request_target()));
        connect_switchable_service(dispatcher, self.operations().bounds())
    }

    /// The operations of `registry` that no built-in service answers.
    ///
    /// An operation in the contract that has no handler would answer `unimplemented` at run time; the daemon checks
    /// at start that none is missing.
    #[must_use]
    pub fn unserved(&self, registry: &OperationRegistry) -> Vec<String> {
        use connectrpc::Dispatcher as _;
        let router = self.router();
        registry
            .operations()
            .iter()
            .filter(|operation| {
                let path = operation.path();
                router.lookup(path.trim_start_matches('/')).is_none()
            })
            .map(precision_registry::RegisteredOperation::path)
            .collect()
    }
}
