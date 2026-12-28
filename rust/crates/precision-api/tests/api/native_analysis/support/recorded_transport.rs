use connectrpc::ConnectError;
use connectrpc::client::{BoxFuture, ClientBody, ClientTransport};
use http::{Request, Response};
use precision_transport::{LocalBody, LocalTransport};
use std::sync::{Arc, Mutex};

/// Actual transport with an observation of every dispatched method identity.
#[derive(Clone, Debug)]
pub(in crate::native_analysis) struct RecordedTransport {
    inner: LocalTransport,
    paths: Arc<Mutex<Vec<String>>>,
}

impl RecordedTransport {
    pub(in crate::native_analysis) fn new(inner: LocalTransport) -> Self {
        Self {
            inner,
            paths: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub(in crate::native_analysis) fn paths(&self) -> Vec<String> {
        self.paths.lock().unwrap().clone()
    }
}

impl ClientTransport for RecordedTransport {
    type ResponseBody = LocalBody;
    type Error = ConnectError;

    fn send(
        &self,
        request: Request<ClientBody>,
    ) -> BoxFuture<'static, Result<Response<LocalBody>, ConnectError>> {
        self.paths
            .lock()
            .unwrap()
            .push(request.uri().path().to_owned());
        self.inner.send(request)
    }
}
