use std::time::Duration;

/// Journal sequence of a daemon started again, told apart from the one of the first.
pub(crate) const RESTARTED_SEQUENCE: u64 = 8;

/// Longest time a test waits for a client that must give up by itself.
pub(crate) const GIVE_UP_AFTER: Duration = Duration::from_secs(120);

/// Time a test leaves a second copy of a request to arrive.
pub(crate) const SECOND_COPY_WAIT: Duration = Duration::from_millis(200);

/// Times a scripted peer tries to take a name its former holder is giving up.
pub(crate) const BIND_ATTEMPTS: u32 = 500;

/// Pause between two of these tries.
pub(crate) const BIND_PAUSE: Duration = Duration::from_millis(10);

/// Bytes a flooding peer sends before it stops without ending its answer.
pub(crate) const FLOOD_BYTES: usize = 1 << 20;

/// Header that asks the status handler to report the peer it sees.
pub(crate) const REPORT_PEER_HEADER: &str = "x-report-peer";

/// What the status handler reports as the peer when the request carries none.
pub(crate) const NO_PEER: &str = "none";

/// Security identifier of the local system.
#[cfg(windows)]
pub(crate) const LOCAL_SYSTEM: &str = "S-1-5-18";

/// Security identifier of the administrators group.
#[cfg(windows)]
pub(crate) const ADMINISTRATORS: &str = "S-1-5-32-544";

/// Groups a private directory excludes: everyone, users and authenticated users.
#[cfg(windows)]
pub(crate) const BROAD_GROUPS: [&str; 3] = ["S-1-1-0", "S-1-5-32-545", "S-1-5-11"];
