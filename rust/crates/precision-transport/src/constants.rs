//! Names, sizes and times of the local endpoint.

/// Maximum account identifier characters for fifteen SID sub-authorities.
pub(crate) const MAX_ACCOUNT_CHARACTERS: usize = 184;

/// Minimum SID components: revision, authority and one sub-authority.
#[cfg(windows)]
pub(crate) const MIN_SID_PARTS: usize = 3;

/// Maximum SID components: revision, authority and fifteen sub-authorities.
#[cfg(windows)]
pub(crate) const MAX_SID_PARTS: usize = 17;

/// First-revision security identifier prefix.
#[cfg(windows)]
pub(crate) const SID_PREFIX: &str = "S-1-";

/// Unix account prefix for a user number.
#[cfg(unix)]
pub(crate) const ACCOUNT_PREFIX: &str = "uid:";

/// Unix socket file extension.
#[cfg(unix)]
pub(crate) const SOCKET_EXTENSION: &str = "sock";

/// Content type of a Connect panic response.
pub(crate) const ERROR_CONTENT_TYPE: &str = "application/json";

use std::time::Duration;

/// Directory, in the private location of the user, that holds everything Precision publishes there.
pub const PRIVATE_PARENT_DIRECTORY: &str = "precision";

/// Directory, in [`PRIVATE_PARENT_DIRECTORY`], that holds the endpoint directory of each project.
pub const ENDPOINTS_DIRECTORY: &str = "endpoints";

/// File, in the endpoint directory, that publishes the endpoint of the running daemon.
pub const RECORD_FILE_NAME: &str = "endpoint.json";

/// Prefix of the name of an endpoint; the rest is drawn at random for each run of the daemon.
pub const ENDPOINT_NAME_PREFIX: &str = "precision-";

/// Number of random bytes in the name of an endpoint.
pub const ENDPOINT_NAME_RANDOM_BYTES: usize = 16;

/// Number of random bytes of the secret the endpoint record shares with the daemon that wrote it.
pub const ENDPOINT_NONCE_BYTES: usize = 32;

/// Number of hexadecimal characters encoding one byte.
pub const HEX_CHARACTERS_PER_BYTE: usize = 2;

/// Number of random bytes of the challenge a client sends to verify the daemon.
pub const CHALLENGE_BYTES: usize = 16;

/// Path of the request that proves an endpoint belongs to the daemon that published it.
pub const IDENTITY_PATH: &str = "/precision.transport/identity";

/// Header that carries the challenge of the identity request.
pub const CHALLENGE_HEADER: &str = "precision-challenge";

/// Largest endpoint record the client reads, in bytes.
pub const MAX_RECORD_BYTES: u64 = 4096;

/// Longest endpoint name the client accepts from a record, in characters.
pub const MAX_ENDPOINT_NAME_CHARACTERS: usize = 64;

/// Authority of the requests: the endpoint is local and the server does not look at it.
pub const REQUEST_AUTHORITY: &str = "http://localhost";

/// Time a daemon has to take a connection of a client and to prove itself over it.
pub const PROOF_TIMEOUT: Duration = Duration::from_secs(20);

/// Connections a request is offered to before it is given up.
/// A request a connection handed back was never written to it, so another offer sends nothing twice.
pub const OFFERS_OF_AN_UNSENT_REQUEST: u32 = 2;

/// Time a connection may take to send the headers of an HTTP/1.1 request.
pub const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(10);

/// Interval at which the daemon pings an HTTP/2 connection that is idle.
pub const KEEP_ALIVE_INTERVAL: Duration = Duration::from_secs(30);

/// Time a peer has to answer a keep-alive ping before the connection is closed.
pub const KEEP_ALIVE_TIMEOUT: Duration = Duration::from_secs(10);

/// Time the daemon waits for the connections to finish when it shuts down.
pub const DRAIN_TIMEOUT: Duration = Duration::from_secs(5);

/// Pause after a failed accept, so that a failing listener does not spin.
pub const ACCEPT_RETRY_PAUSE: Duration = Duration::from_millis(50);

/// Failed accepts in a row after which the daemon stops serving.
pub const MAX_CONSECUTIVE_ACCEPT_ERRORS: u32 = 64;

/// Body of the response to a request the daemon panicked on.
pub const PANIC_RESPONSE_BODY: &str = r#"{"code":"internal","message":"internal server error"}"#;

/// File mode of the endpoint directory on Unix: the owner only.
#[cfg(unix)]
pub const OWNER_ONLY_DIRECTORY_MODE: u32 = 0o700;

/// The permission bits of the group and of the others on Unix, which a private directory has none of.
#[cfg(unix)]
pub const FOREIGN_ACCESS_MODE_BITS: u32 = 0o077;

/// File mode of the socket on Unix: the owner only.
#[cfg(unix)]
pub const OWNER_ONLY_SOCKET_MODE: u32 = 0o600;

/// Access mask the pipe grants its user: generic read and write with synchronize, and no right to delete the pipe
/// or to change its descriptor.
#[cfg(windows)]
pub const WINDOWS_CLIENT_ACCESS_MASK: &str = "0x0012019F";

/// Opens directory handles for security inspection.
/// See <https://learn.microsoft.com/windows/win32/fileio/file-attribute-constants>.
#[cfg(windows)]
pub const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;

/// Opens the reparse point itself rather than its target.
/// See <https://learn.microsoft.com/windows/win32/fileio/file-attribute-constants>.
#[cfg(windows)]
pub const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

/// Allows concurrent readers of a pinned file-system object.
/// See <https://learn.microsoft.com/windows/win32/fileio/creating-and-opening-files>.
#[cfg(windows)]
pub const FILE_SHARE_READ: u32 = 0x0000_0001;

/// Marks a file-system redirection object.
/// See <https://learn.microsoft.com/windows/win32/fileio/file-attribute-constants>.
#[cfg(windows)]
pub const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;

/// Namespace the local named pipes live in.
/// See <https://learn.microsoft.com/windows/win32/ipc/pipe-names>.
#[cfg(windows)]
pub const PIPE_NAMESPACE: &str = r"\\.\pipe\";

/// Impersonation level a client states for the server of its pipe: it may neither identify the client nor act for it.
/// See <https://learn.microsoft.com/windows/win32/api/winnt/ne-winnt-security_impersonation_level>.
#[cfg(windows)]
pub const SECURITY_ANONYMOUS_LEVEL: u32 = 0;

/// Error of the system when every instance of a pipe is taken.
/// See <https://learn.microsoft.com/windows/win32/debug/system-error-codes--0-499->.
#[cfg(windows)]
pub const ERROR_PIPE_BUSY: i32 = 231;

/// Pause before a taken pipe is tried again.
#[cfg(windows)]
pub const PIPE_BUSY_PAUSE: Duration = Duration::from_millis(10);

/// Trusted administrative owner accepted before assigning the current user.
#[cfg(windows)]
pub const WINDOWS_ADMINISTRATORS_SID: &str = "S-1-5-32-544";

/// Name of the component that sets the owner of a security descriptor string.
#[cfg(windows)]
pub const SDDL_OWNER_COMPONENT: &str = "O:";

/// File mode of a published endpoint record on Unix.
#[cfg(unix)]
pub const OWNER_ONLY_RECORD_MODE: u32 = 0o600;

/// Trusted system account allowed to administer the private location's parent.
#[cfg(windows)]
pub const WINDOWS_SYSTEM_SID: &str = "S-1-5-18";

/// Allows directory content updates while the directory object remains pinned.
/// See <https://learn.microsoft.com/windows/win32/fileio/creating-and-opening-files>.
#[cfg(windows)]
pub const FILE_SHARE_WRITE: u32 = 0x0000_0002;

/// Allows a staged record to be renamed before its published handle is pinned.
/// See <https://learn.microsoft.com/windows/win32/fileio/creating-and-opening-files>.
#[cfg(windows)]
pub const FILE_SHARE_DELETE: u32 = 0x0000_0004;

/// Endpoint fixture directory length beyond the legacy Windows path budget.
#[cfg(all(test, windows))]
pub(crate) const LONG_RECORD_DIRECTORY_UNITS: usize = 300;
