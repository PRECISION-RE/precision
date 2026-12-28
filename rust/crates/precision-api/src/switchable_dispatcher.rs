use std::fmt;
use std::sync::{Arc, RwLock};

use bytes::Bytes;
use connectrpc::dispatcher::{RequestStream, StreamingResult, UnaryResult};
use connectrpc::{CodecFormat, Dispatcher, MethodDescriptor, Payload, RequestContext};

/// A dispatcher whose target can change while it serves.
///
/// A daemon that holds a store its build refuses serves the maintenance operations until the operator lifts the
/// refusal; it then serves the project operations over the same endpoint. The connections stay up and each request
/// goes to the dispatcher current when it arrives.
#[derive(Clone)]
pub struct SwitchableDispatcher {
    current: Arc<RwLock<Arc<crate::RequestTarget>>>,
}

impl SwitchableDispatcher {
    /// A dispatcher that serves `initial` until it is switched.
    #[must_use]
    pub fn new(initial: Arc<crate::RequestTarget>) -> Self {
        Self {
            current: Arc::new(RwLock::new(initial)),
        }
    }

    /// Serves `next` from the next request on; a request already dispatched finishes on the target it started on.
    pub fn switch(&self, next: Arc<crate::RequestTarget>) {
        let mut current = self
            .current
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *current = next;
    }

    pub(crate) fn target(&self) -> Arc<crate::RequestTarget> {
        Arc::clone(
            &self
                .current
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        )
    }

    pub(crate) fn prepare_request(
        &self,
    ) -> Result<
        std::ops::ControlFlow<(), crate::request_target::PreparedRequestTarget>,
        crate::request_authority_error::RequestAuthorityError,
    > {
        if precision_wire_model::projection_checkpoint()
            .map_err(precision_journal::DerivedError::from)
            .map_err(precision_journal::JournalError::from)
            .map_err(precision_operations::OperationError::from)?
            .is_break()
        {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        crate::request_target::PreparedRequestTarget::begin(self.target())
    }
}

impl fmt::Debug for SwitchableDispatcher {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SwitchableDispatcher")
            .finish_non_exhaustive()
    }
}

impl Dispatcher for SwitchableDispatcher {
    fn lookup(&self, path: &str) -> Option<MethodDescriptor> {
        self.target().dispatcher().lookup(path)
    }

    fn call_unary(
        &self,
        path: &str,
        ctx: RequestContext,
        request: Payload,
        format: CodecFormat,
    ) -> UnaryResult {
        self.target()
            .dispatcher()
            .call_unary(path, ctx, request, format)
    }

    fn call_server_streaming(
        &self,
        path: &str,
        ctx: RequestContext,
        request: Bytes,
        format: CodecFormat,
    ) -> StreamingResult {
        self.target()
            .dispatcher()
            .call_server_streaming(path, ctx, request, format)
    }

    fn call_client_streaming(
        &self,
        path: &str,
        ctx: RequestContext,
        requests: RequestStream,
        format: CodecFormat,
    ) -> UnaryResult {
        self.target()
            .dispatcher()
            .call_client_streaming(path, ctx, requests, format)
    }

    fn call_bidi_streaming(
        &self,
        path: &str,
        ctx: RequestContext,
        requests: RequestStream,
        format: CodecFormat,
    ) -> StreamingResult {
        self.target()
            .dispatcher()
            .call_bidi_streaming(path, ctx, requests, format)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_preparation_preserves_an_earlier_borrowed_stop() {
        let target = crate::RequestTarget::maintenance(
            Arc::new(connectrpc::Router::new()),
            precision_resource_bounds::ResourceBounds::default(),
        );
        let dispatcher = SwitchableDispatcher::new(Arc::new(target));
        let result = precision_wire_model::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            assert!(matches!(
                dispatcher.prepare_request(),
                Ok(std::ops::ControlFlow::Break(()))
            ));
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(result, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }
}
