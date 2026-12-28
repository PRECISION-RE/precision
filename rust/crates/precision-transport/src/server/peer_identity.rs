use interprocess::local_socket::PeerCreds;
use interprocess::local_socket::traits::StreamCommon;

/// OS-reported identity of the process connected to the daemon.
///
/// Optional metadata for request diagnostics.
/// Unix metadata includes the kernel-recorded effective user identifier.
/// Process identifiers may be reused after process exit and are never credentials.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeerIdentity {
    process: Option<u32>,
    user: Option<u32>,
}

impl PeerIdentity {
    /// The identity of the peer of `stream`, `None` when the system does not tell.
    pub(crate) fn of(stream: &impl StreamCommon) -> Option<Self> {
        let credentials = match stream.peer_creds() {
            Ok(credentials) => credentials,
            Err(error) => {
                tracing::warn!(%error, "the operating system did not report the connection peer");
                return None;
            }
        };
        Some(Self {
            process: Self::process_of(credentials),
            user: Self::user_of(credentials),
        })
    }

    #[cfg(unix)]
    fn process_of(credentials: PeerCreds) -> Option<u32> {
        credentials
            .pid()
            .and_then(|process| u32::try_from(process).ok())
    }

    #[cfg(not(unix))]
    fn process_of(credentials: PeerCreds) -> Option<u32> {
        credentials.pid()
    }

    #[cfg(unix)]
    fn user_of(credentials: PeerCreds) -> Option<u32> {
        credentials.euid()
    }

    #[cfg(not(unix))]
    #[expect(
        clippy::missing_const_for_fn,
        reason = "the Unix build of this function reads the credentials at run time"
    )]
    fn user_of(_credentials: PeerCreds) -> Option<u32> {
        None
    }

    /// The number of the process at the other end.
    #[must_use]
    pub const fn process(&self) -> Option<u32> {
        self.process
    }

    /// The effective user number of the process at the other end, on the systems that record one.
    #[must_use]
    pub const fn user(&self) -> Option<u32> {
        self.user
    }
}
