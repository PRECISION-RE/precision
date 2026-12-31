//! The local endpoint of the daemon and the transports that reach its handlers.
//!
//! Named pipes on Windows and filesystem sockets on Unix admit the daemon's OS account.
//! Each run binds a random endpoint before publishing its private discovery record.
//! A client has each connection prove the record's nonce before a request goes over it.
//! A lost connection leads back to the published record, never to the name it held.
//! Missing records, foreign accounts and unreachable endpoints produce distinct errors.
//! A request without an answer says whether it left: see [`ExchangeError`].
//!
//! [`LocalTransport::in_process`] reaches the same handlers in the calling process.

#![forbid(unsafe_code)]

mod client;
pub mod constants;
mod endpoint;
mod error;
mod platform;
mod server;

pub use client::{DaemonLink, EndpointClient, LocalBody, LocalTransport};
pub use endpoint::{AccountId, EndpointDirectory, EndpointName, EndpointRecord, ProjectKey};
#[cfg(windows)]
pub use error::SecurityIdentifierError;
pub use error::{AccountIdError, EndpointNameError, ExchangeError, TransportError};
pub use server::{DaemonEndpoint, PanicResponder, PeerIdentity, ServedBody, contain_panics};
