//! The endpoint on Unix: a socket file in a directory only its owner can enter, with the mode of its owner.

use std::fs;
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};

use interprocess::local_socket::tokio::Stream;
use interprocess::local_socket::traits::tokio::Stream as _;
use interprocess::local_socket::{GenericFilePath, ListenerOptions, Name, ToFsName};
use interprocess::os::unix::local_socket::ListenerOptionsExt;

use crate::constants::{
    ACCOUNT_PREFIX, FOREIGN_ACCESS_MODE_BITS, OWNER_ONLY_DIRECTORY_MODE, OWNER_ONLY_SOCKET_MODE,
    SOCKET_EXTENSION,
};
use crate::endpoint::{AccountId, EndpointName};
use crate::error::TransportError;

/// The user the process runs as.
pub(crate) fn current_account() -> Result<AccountId, TransportError> {
    let uid = rustix::process::getuid().as_raw();
    AccountId::parse(&format!("{ACCOUNT_PREFIX}{uid}")).map_err(TransportError::AccountRefused)
}

/// The name of the socket of `name` in `directory`.
pub(crate) fn local_name(directory: &Path, name: &EndpointName) -> io::Result<Name<'static>> {
    let path = directory.join(format!("{}.{SOCKET_EXTENSION}", name.as_str()));
    Ok(path.to_fs_name::<GenericFilePath>()?.into_owned())
}

/// Opens a connection to the socket of `name` in `directory`.
///
/// # Errors
///
/// What the system reports when the socket cannot be reached.
pub(crate) async fn dial(directory: &Path, name: &EndpointName) -> io::Result<Stream> {
    Stream::connect(local_name(directory, name)?).await
}

/// The options of a listener that only the owner of the socket can connect to.
#[expect(
    clippy::unnecessary_wraps,
    reason = "the Windows build of this function can fail, and both builds share one signature"
)]
pub(crate) fn listener_options(
    name: Name<'static>,
    _account: &AccountId,
) -> Result<ListenerOptions<'static>, TransportError> {
    Ok(ListenerOptions::new()
        .name(name)
        .mode(OWNER_ONLY_SOCKET_MODE))
}

/// Runtime directory, falling back to the user's local data directory.
pub(crate) fn private_base() -> Option<PathBuf> {
    dirs::runtime_dir().or_else(dirs::data_local_dir)
}

/// Creates new endpoint directories for the owner and checks existing ones without changing their permissions.
/// Explicit locations must belong to the current user and exclude group and other access.
///
/// # Errors
///
/// [`TransportError::Directory`] when a directory cannot be created or inspected.
/// [`TransportError::DirectoryNotPrivate`] when ownership or permissions admit another user.
pub(crate) fn prepare_directory(
    path: &Path,
    private_root: Option<&Path>,
) -> Result<(), TransportError> {
    for level in private_levels(path, private_root) {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(OWNER_ONLY_DIRECTORY_MODE)
            .create(level)
            .map_err(|source| TransportError::Directory {
                path: level.to_path_buf(),
                source,
            })?;
        require_private(level)?;
    }
    Ok(())
}

/// Visit the trusted parent first. Never look through a rejected level to inspect a child.
fn private_levels<'a>(
    path: &'a Path,
    private_root: Option<&Path>,
) -> impl Iterator<Item = &'a Path> {
    let root = private_root.unwrap_or(path);
    path.ancestors()
        .take_while(|level| level.starts_with(root))
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
}

/// Checks, before a client reads the record, that the directory and each level of the default tree above it are
/// the user's alone.
/// Nothing is created nor changed.
///
/// # Errors
///
/// [`TransportError::Directory`] when a directory cannot be inspected.
/// [`TransportError::DirectoryNotPrivate`] when ownership or permissions admit another user.
pub(crate) fn verify_directory(
    path: &Path,
    private_root: Option<&Path>,
) -> Result<(), TransportError> {
    for level in private_levels(path, private_root) {
        require_private(level)?;
    }
    Ok(())
}

/// Refuses a directory another user owns or can enter.
fn require_private(path: &Path) -> Result<(), TransportError> {
    let metadata = fs::symlink_metadata(path).map_err(|source| TransportError::Directory {
        path: path.to_path_buf(),
        source,
    })?;
    let owned = metadata.uid() == rustix::process::getuid().as_raw();
    let closed = metadata.mode() & FOREIGN_ACCESS_MODE_BITS == 0;
    if metadata.is_dir() && owned && closed {
        Ok(())
    } else {
        Err(TransportError::DirectoryNotPrivate {
            path: path.to_path_buf(),
        })
    }
}

#[cfg(test)]
mod tests;
