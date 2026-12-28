use std::collections::BTreeSet;
use std::fmt;
use std::future::Future;
use std::sync::Arc;

use bytes::Bytes;
use connectrpc::dispatcher::{RequestStream, StreamingResult, UnaryResult};
use connectrpc::{
    CodecFormat, ConnectError, Dispatcher, MethodDescriptor, Payload, RequestContext, Router,
};
use precision_store::Store;

use super::maintenance_handlers::standing_error;
use super::maintenance_state::MaintenanceState;

/// The dispatcher of a maintenance daemon: the store lifecycle operations are answered, every other operation of the
/// contract is refused with the typed refusal of the store.
pub struct MaintenanceDispatcher<S: Store + Clone> {
    lifecycle: Router,
    refused: BTreeSet<String>,
    state: Arc<MaintenanceState<S>>,
}

impl<S: Store + Clone> MaintenanceDispatcher<S> {
    pub(super) const fn new(
        lifecycle: Router,
        refused: BTreeSet<String>,
        state: Arc<MaintenanceState<S>>,
    ) -> Self {
        Self {
            lifecycle,
            refused,
            state,
        }
    }

    fn answers(&self, path: &str) -> bool {
        self.lifecycle.lookup(path).is_some()
    }
}

impl<S: Store + Clone> fmt::Debug for MaintenanceDispatcher<S> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MaintenanceDispatcher")
            .field("refused", &self.refused.len())
            .finish_non_exhaustive()
    }
}

impl<S> MaintenanceDispatcher<S>
where
    S: Store + Clone + Send + Sync + 'static,
{
    /// The error a project operation receives: the refusal the store has now.
    fn refusal(&self) -> impl Future<Output = ConnectError> + Send + 'static {
        let state = Arc::clone(&self.state);
        async move { standing_error(&state.standing()) }
    }
}

impl<S> Dispatcher for MaintenanceDispatcher<S>
where
    S: Store + Clone + Send + Sync + 'static,
{
    fn lookup(&self, path: &str) -> Option<MethodDescriptor> {
        self.lifecycle.lookup(path).or_else(|| {
            self.refused
                .contains(path)
                .then(|| MethodDescriptor::unary(false))
        })
    }

    fn call_unary(
        &self,
        path: &str,
        ctx: RequestContext,
        request: Payload,
        format: CodecFormat,
    ) -> UnaryResult {
        if self.answers(path) {
            return self.lifecycle.call_unary(path, ctx, request, format);
        }
        let refusal = self.refusal();
        Box::pin(async move { Err(refusal.await) })
    }

    fn call_server_streaming(
        &self,
        path: &str,
        ctx: RequestContext,
        request: Bytes,
        format: CodecFormat,
    ) -> StreamingResult {
        self.lifecycle
            .call_server_streaming(path, ctx, request, format)
    }

    fn call_client_streaming(
        &self,
        path: &str,
        ctx: RequestContext,
        requests: RequestStream,
        format: CodecFormat,
    ) -> UnaryResult {
        self.lifecycle
            .call_client_streaming(path, ctx, requests, format)
    }

    fn call_bidi_streaming(
        &self,
        path: &str,
        ctx: RequestContext,
        requests: RequestStream,
        format: CodecFormat,
    ) -> StreamingResult {
        self.lifecycle
            .call_bidi_streaming(path, ctx, requests, format)
    }
}
