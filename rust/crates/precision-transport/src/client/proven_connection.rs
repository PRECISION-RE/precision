//! A connection to the daemon, proven before any request of a caller goes over it.

use std::error::Error;

use bytes::Bytes;
use connectrpc::client::{ClientBody, full_body};
use http::{Method, Request};
use http_body_util::{BodyExt, LengthLimitError, Limited};
use hyper::client::conn::http2::{Builder, SendRequest};
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};

use crate::constants::{
    CHALLENGE_BYTES, CHALLENGE_HEADER, IDENTITY_PATH, PROOF_TIMEOUT, REQUEST_AUTHORITY,
};
use crate::endpoint::{AccountId, EndpointDirectory, EndpointRecord, random_hex};
use crate::error::TransportError;
use crate::platform;

/// Opens a connection to the daemon the record of `directory` names, and has it prove it is that daemon.
///
/// The sender returned belongs to this one connection: it never dials, so the proof holds for every request it sends.
///
/// # Errors
///
/// The errors of [`crate::EndpointClient::connect`].
pub(super) async fn open(
    directory: &EndpointDirectory,
) -> Result<SendRequest<ClientBody>, TransportError> {
    let record = directory.read_record()?;
    if record.account() != &AccountId::current()? {
        return Err(TransportError::LockHeldByAnotherAccount);
    }
    tokio::time::timeout(PROOF_TIMEOUT, dial_and_prove(directory, &record))
        .await
        .map_err(|_elapsed| TransportError::ProofTimedOut {
            name: record.name().to_string(),
            limit: PROOF_TIMEOUT,
        })?
}

async fn dial_and_prove(
    directory: &EndpointDirectory,
    record: &EndpointRecord,
) -> Result<SendRequest<ClientBody>, TransportError> {
    let stream = platform::dial(directory.socket_directory(), record.name())
        .await
        .map_err(|source| unreachable(record, source))?;
    let (mut sender, connection) = Builder::new(TokioExecutor::new())
        .timer(TokioTimer::new())
        .handshake(TokioIo::new(stream))
        .await
        .map_err(|source| unreachable(record, source))?;
    tokio::spawn(async move {
        if let Err(error) = connection.await {
            tracing::debug!(%error, "the connection to the daemon ended with an error");
        }
    });
    prove(&mut sender, record).await?;
    Ok(sender)
}

/// Sends a fresh challenge and checks that the answer proves knowledge of the nonce of `record`.
///
/// No more than the length of a proof is read, whatever the other end sends.
async fn prove(
    sender: &mut SendRequest<ClientBody>,
    record: &EndpointRecord,
) -> Result<(), TransportError> {
    let not_verified = || TransportError::AssociationNotVerified {
        name: record.name().to_string(),
    };
    let challenge = random_hex(CHALLENGE_BYTES)?;
    let request = Request::builder()
        .method(Method::GET)
        .uri(format!("{REQUEST_AUTHORITY}{IDENTITY_PATH}"))
        .header(CHALLENGE_HEADER, &challenge)
        .body(full_body(Bytes::new()))
        .map_err(|source| unreachable(record, source))?;
    let response = sender
        .send_request(request)
        .await
        .map_err(|source| unreachable(record, source))?;
    if !response.status().is_success() {
        return Err(not_verified());
    }
    let proof = record.proof(&challenge);
    let answer = Limited::new(response.into_body(), proof.len())
        .collect()
        .await
        .map_err(|source| {
            if source.is::<LengthLimitError>() {
                not_verified()
            } else {
                unreachable(record, source)
            }
        })?
        .to_bytes();
    if answer == proof.as_bytes() {
        Ok(())
    } else {
        Err(not_verified())
    }
}

fn unreachable(
    record: &EndpointRecord,
    source: impl Into<Box<dyn Error + Send + Sync>>,
) -> TransportError {
    TransportError::EndpointUnreachable {
        name: record.name().to_string(),
        source: source.into(),
    }
}
