use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use bytes::Bytes;
use http::{Request, Response, StatusCode};
use http_body_util::BodyExt;
use http_body_util::Full;
use tower::Service;
use tower_http::BoxError;
use tower_http::body::UnsyncBoxBody;

use super::peer_identity::PeerIdentity;
use crate::constants::{CHALLENGE_HEADER, IDENTITY_PATH};
use crate::endpoint::EndpointRecord;

/// The body of every response the daemon serves.
pub type ServedBody = UnsyncBoxBody<Bytes, BoxError>;

/// Answers the identity request of a client before any request reaches the Connect service.
///
/// A client sends a random challenge; the answer proves knowledge of the nonce the daemon published in its endpoint
/// record, so the client knows that what answers is the daemon that published the record.
#[derive(Debug, Clone)]
pub(crate) struct IdentityService<S> {
    inner: S,
    record: Arc<EndpointRecord>,
    peer: Option<PeerIdentity>,
}

impl<S> IdentityService<S> {
    /// `inner` served behind the identity request of `record`, to a client that is `peer`.
    pub(crate) const fn new(
        inner: S,
        record: Arc<EndpointRecord>,
        peer: Option<PeerIdentity>,
    ) -> Self {
        Self {
            inner,
            record,
            peer,
        }
    }
}

impl<S, ReqBody> Service<Request<ReqBody>> for IdentityService<S>
where
    S: Service<Request<ReqBody>, Response = Response<ServedBody>>,
    S::Future: Send + 'static,
    S::Error: Send + 'static,
{
    type Response = Response<ServedBody>;
    type Error = S::Error;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    fn poll_ready(&mut self, context: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(context)
    }

    fn call(&mut self, mut request: Request<ReqBody>) -> Self::Future {
        if request.uri().path() != IDENTITY_PATH {
            if let Some(peer) = self.peer {
                request.extensions_mut().insert(peer);
            }
            return Box::pin(self.inner.call(request));
        }
        let challenge = request
            .headers()
            .get(CHALLENGE_HEADER)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let response = challenge.map_or_else(
            || {
                let mut refused = Response::new(empty_body());
                *refused.status_mut() = StatusCode::BAD_REQUEST;
                refused
            },
            |challenge| {
                let proof = self.record.proof(&challenge);
                Response::new(served_body(Bytes::from(proof)))
            },
        );
        Box::pin(std::future::ready(Ok(response)))
    }
}

fn empty_body() -> ServedBody {
    served_body(Bytes::new())
}

fn served_body(bytes: Bytes) -> ServedBody {
    UnsyncBoxBody::new(Full::new(bytes).map_err(|never| -> BoxError { match never {} }))
}
