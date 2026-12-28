//! The way of a client to the daemon of one endpoint directory, over one proven connection at a time.

use std::sync::Arc;

use connectrpc::client::ClientBody;
use connectrpc::{ConnectError, ErrorCode};
use http::{Request, Response};
use hyper::body::Incoming;
use hyper::client::conn::http2::SendRequest;
use tokio::sync::Mutex;

use super::proven_connection;
use crate::constants::OFFERS_OF_AN_UNSENT_REQUEST;
use crate::endpoint::EndpointDirectory;
use crate::error::{ExchangeError, TransportError};

/// The link of a client to its daemon, shared by the clones of a transport.
///
/// It holds at most one connection, and only a proven one.
/// A lost connection leads back to the published record, so that a restarted daemon is found and proven as a new one.
#[derive(Debug, Clone)]
pub struct DaemonLink {
    state: Arc<LinkState>,
}

#[derive(Debug)]
struct LinkState {
    directory: EndpointDirectory,
    held: Mutex<Option<SendRequest<ClientBody>>>,
}

impl DaemonLink {
    /// A link that holds no connection yet.
    pub(super) fn new(directory: EndpointDirectory) -> Self {
        Self {
            state: Arc::new(LinkState {
                directory,
                held: Mutex::new(None),
            }),
        }
    }

    /// The sender of the proven connection, opened and proven first when none is held.
    pub(super) async fn sender(&self) -> Result<SendRequest<ClientBody>, TransportError> {
        let mut held = self.state.held.lock().await;
        if let Some(sender) = held.as_ref().filter(|sender| !sender.is_closed()) {
            return Ok(sender.clone());
        }
        *held = None;
        let sender = proven_connection::open(&self.state.directory).await?;
        *held = Some(sender.clone());
        Ok(sender)
    }

    /// Sends `request` over a proven connection.
    ///
    /// A request the connection hands back was never written to it, so it is offered to a new proven connection.
    /// A request a connection took is never sent again.
    ///
    /// # Errors
    ///
    /// A [`ConnectError`] whose source is the [`ExchangeError`] saying whether the request left.
    pub(super) async fn send(
        &self,
        request: Request<ClientBody>,
    ) -> Result<Response<Incoming>, ConnectError> {
        self.exchange(request).await.map_err(|failure| {
            if failure.was_sent() {
                let message = format!("the answer of the daemon was lost: {failure}");
                ConnectError::new(ErrorCode::Unknown, message).with_source(failure)
            } else {
                ConnectError::unavailable_from_transport("the request was not sent", failure)
            }
        })
    }

    async fn exchange(
        &self,
        mut request: Request<ClientBody>,
    ) -> Result<Response<Incoming>, ExchangeError> {
        let mut offer = 1;
        loop {
            let mut sender = self
                .sender()
                .await
                .map_err(|source| ExchangeError::NotConnected(Arc::new(source)))?;
            let mut refused = match sender.try_send_request(request).await {
                Ok(response) => return Ok(response),
                Err(refused) => refused,
            };
            let Some(unsent) = refused.take_message() else {
                return Err(ExchangeError::AnswerLost(Arc::new(refused.into_error())));
            };
            if offer >= OFFERS_OF_AN_UNSENT_REQUEST {
                return Err(ExchangeError::NotTaken(Arc::new(refused.into_error())));
            }
            request = unsent;
            offer += 1;
        }
    }
}
