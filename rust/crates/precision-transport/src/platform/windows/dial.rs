//! The client side of the pipe, opened so that its server cannot act as the user.

use std::io;
use std::path::Path;

use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient};

use crate::constants::{
    ERROR_PIPE_BUSY, PIPE_BUSY_PAUSE, PIPE_NAMESPACE, SECURITY_ANONYMOUS_LEVEL,
};
use crate::endpoint::EndpointName;

/// Opens a connection to the pipe of `name` at the anonymous impersonation level.
///
/// The server of the pipe learns neither who the client is nor how to act for it.
/// A pipe whose instances are all taken is tried again until the caller gives up.
///
/// # Errors
///
/// What the system reports when the pipe cannot be opened.
pub(crate) async fn dial(_directory: &Path, name: &EndpointName) -> io::Result<NamedPipeClient> {
    let path = format!("{PIPE_NAMESPACE}{name}");
    loop {
        let opened = ClientOptions::new()
            .security_qos_flags(SECURITY_ANONYMOUS_LEVEL)
            .open(&path);
        match opened {
            Err(error) if error.raw_os_error() == Some(ERROR_PIPE_BUSY) => {
                tokio::time::sleep(PIPE_BUSY_PAUSE).await;
            }
            opened => return opened,
        }
    }
}
