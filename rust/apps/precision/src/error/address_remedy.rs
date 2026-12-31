//! What a user does next when the address of a daemon is refused.

use precision_transport::TransportError;

/// What a chosen folder has to be for Precision to publish an address below it.
#[cfg(windows)]
macro_rules! folder_requirement {
    () => {
        "one that only your account can write"
    };
}

/// What a chosen folder has to be for Precision to publish an address below it.
#[cfg(unix)]
macro_rules! folder_requirement {
    () => {
        "one of your own that no other account can read, enter or write, or one that does not exist yet"
    };
}

/// For a daemon or an MCP server that could not publish its address.
const PUBLISH_ELSEWHERE: &str = concat!(
    "start this command with --endpoint-directory (PRECISION_ENDPOINT_DIRECTORY) naming another folder, ",
    folder_requirement!(),
    ", and give that folder to every precision command of the project. ",
    "Precision keeps a private folder of its own in it for each project and changes no right of your folders"
);

/// For a command that refuses the place a daemon published in.
const REACH_ELSEWHERE: &str = concat!(
    "stop any program that holds the project, then start it again with --endpoint-directory ",
    "(PRECISION_ENDPOINT_DIRECTORY) naming another folder, ",
    folder_requirement!(),
    ", and give that folder to this command"
);

const REPLACE_THE_RECORD: &str = concat!(
    "stop any program that holds the project, then start its daemon again: ",
    "it writes its own record over this one"
);

const HOLDER_PUBLISHES_NOTHING: &str = concat!(
    "the program that holds the project publishes no address for this account here: ",
    "work through it, or run the command again once it is closed"
);

/// For the process that could not publish the address of its project.
pub(super) fn of_publisher(error: &TransportError) -> Option<&'static str> {
    let elsewhere = refuses_the_place(error)
        || matches!(
            error,
            TransportError::Directory { .. }
                | TransportError::PublishRecord { .. }
                | TransportError::NoPrivateLocation
        );
    elsewhere.then_some(PUBLISH_ELSEWHERE)
}

/// For a command that looked for the daemon of a project and refused what it found.
pub(super) fn of_client(error: &TransportError) -> Option<&'static str> {
    match error {
        TransportError::RecordOfAnOlderBuild { .. }
        | TransportError::RecordOfAnotherProject { .. } => Some(REPLACE_THE_RECORD),
        error => refuses_the_place(error).then_some(REACH_ELSEWHERE),
    }
}

/// For a command that needs the daemon of the process that holds the project.
pub(super) fn of_holder(error: &TransportError) -> Option<&'static str> {
    match error {
        TransportError::NoDaemon { .. } => Some(HOLDER_PUBLISHES_NOTHING),
        error => of_client(error),
    }
}

/// Whether a folder or a record is refused for who may use it.
fn refuses_the_place(error: &TransportError) -> bool {
    #[cfg(windows)]
    if matches!(
        error,
        TransportError::SecurityOpen { .. }
            | TransportError::SecurityRead { .. }
            | TransportError::SecurityWrite { .. }
            | TransportError::SecurityOwnerMismatch { .. }
            | TransportError::SecurityAccessMismatch { .. }
            | TransportError::SecurityAclUnprotected { .. }
            | TransportError::SecurityReparsePoint { .. }
            | TransportError::ParentOpenToOthers { .. }
            | TransportError::ParentAccessUnjudged { .. }
    ) {
        return true;
    }
    matches!(error, TransportError::DirectoryNotPrivate { .. })
}
