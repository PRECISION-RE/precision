use super::daemon_link::DaemonLink;
use super::local_transport::LocalTransport;
use crate::endpoint::EndpointDirectory;
use crate::error::TransportError;

/// The client side of the local endpoint of a daemon.
#[derive(Debug, Clone, Copy)]
pub struct EndpointClient;

impl EndpointClient {
    /// A transport to the daemon of `directory`, over a connection already proven.
    ///
    /// Every connection the transport opens is proven by the daemon's nonce before a request goes over it.
    /// A lost connection leads back to the published record, so a restarted daemon is found and proven as a new one.
    ///
    /// On Windows the folder of the project and its record must admit the user alone, wherever that folder is.
    /// On Unix the folder of the record and the folders above it that Precision or the caller chose are the user's alone.
    /// Requires a Tokio runtime.
    ///
    /// # Errors
    ///
    /// [`TransportError::NoDaemon`] when no record is published.
    /// [`TransportError::LockHeldByAnotherAccount`] when the record names another account.
    /// [`TransportError::EndpointUnreachable`] when the endpoint does not answer.
    /// [`TransportError::ProofTimedOut`] when what answers gives no proof in time.
    /// [`TransportError::AssociationNotVerified`] when the daemon's proof is invalid.
    /// Other [`TransportError`] variants identify record and security failures.
    pub async fn connect(directory: &EndpointDirectory) -> Result<LocalTransport, TransportError> {
        let link = DaemonLink::new(directory.clone());
        link.sender().await?;
        Ok(LocalTransport::Endpoint(link))
    }
}
