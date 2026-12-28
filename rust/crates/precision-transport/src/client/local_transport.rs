use std::io;

use bytes::Bytes;
use connectrpc::ConnectError;
use connectrpc::client::{BoxFuture, ClientBody, ClientTransport, ServiceTransport};
use http::{Request, Response};
use http_body_util::BodyExt;
use hyper::body::Body;
use tower::util::BoxCloneSyncService;
use tower::{Service, ServiceExt};
use tower_http::BoxError;

use super::daemon_link::DaemonLink;
use crate::server::contain_panics;

/// The body of every response a [`LocalTransport`] returns.
pub type LocalBody = http_body_util::combinators::UnsyncBoxBody<Bytes, io::Error>;

/// The service of the in-process path, with its types erased.
type InProcessService = BoxCloneSyncService<Request<ClientBody>, Response<LocalBody>, ConnectError>;

/// The way a client reaches the handlers: in the same process, or through the endpoint of a daemon.
///
/// Both ways carry the same bytes to the same handler set, so a command gives the same answer on either.
#[derive(Clone)]
pub enum LocalTransport {
    /// The service is called directly, with no connection.
    InProcess(ServiceTransport<InProcessService>),
    /// The requests go to the daemon over its local endpoint, on proven connections alone.
    Endpoint(DaemonLink),
}

impl std::fmt::Debug for LocalTransport {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InProcess(_) => formatter.write_str("LocalTransport::InProcess"),
            Self::Endpoint(_) => formatter.write_str("LocalTransport::Endpoint"),
        }
    }
}

impl LocalTransport {
    /// A transport that calls `service` in this process.
    ///
    /// The service gets the panic containment the daemon gives its handlers, since no connection of a server
    /// stands between the caller and the handler.
    pub fn in_process<S, B>(service: S) -> Self
    where
        S: Service<Request<ClientBody>, Response = Response<B>> + Clone + Send + Sync + 'static,
        S::Future: Send + 'static,
        S::Error: Into<BoxError> + 'static,
        B: Body<Data = Bytes> + Send + 'static,
        B::Error: Into<BoxError>,
    {
        let contained = contain_panics(service)
            .map_response(|response: Response<_>| response.map(into_local_body))
            .map_err(|error: S::Error| {
                ConnectError::unavailable_from_transport("in-process request failed", error.into())
            });
        Self::InProcess(ServiceTransport::new(BoxCloneSyncService::new(contained)))
    }
}

impl ClientTransport for LocalTransport {
    type ResponseBody = LocalBody;
    type Error = ConnectError;

    fn send(
        &self,
        request: Request<ClientBody>,
    ) -> BoxFuture<'static, Result<Response<Self::ResponseBody>, Self::Error>> {
        match self {
            Self::InProcess(transport) => transport.send(request),
            Self::Endpoint(link) => {
                let link = link.clone();
                Box::pin(async move { Ok(link.send(request).await?.map(into_local_body)) })
            }
        }
    }
}

fn into_local_body<B>(body: B) -> LocalBody
where
    B: Body<Data = Bytes> + Send + 'static,
    B::Error: Into<BoxError>,
{
    body.map_err(|error| io::Error::other(error.into()))
        .boxed_unsync()
}
