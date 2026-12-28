use std::fs;
use std::path::{Path, PathBuf};

#[cfg(unix)]
use std::os::unix::ffi::OsStrExt;
#[cfg(windows)]
use std::os::windows::ffi::OsStrExt;

use sha2::{Digest, Sha256};

use crate::constants::{ENDPOINTS_DIRECTORY, PRIVATE_PARENT_DIRECTORY};
use crate::error::TransportError;
use crate::platform;

/// The endpoint record location keyed by the canonical project path.
///
/// Defaults use the user's runtime directory on Unix and local application data on Windows.
/// Windows clients verify the private directory tree and the record's security descriptor.
/// Unix clients verify the owner and the mode of the directory, the default one or an explicit one.
/// On Windows an explicit location delegates privacy to the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndpointDirectory {
    path: PathBuf,
    private_root: Option<PathBuf>,
}

impl EndpointDirectory {
    /// The private directory of the project at `project`.
    ///
    /// # Errors
    ///
    /// [`TransportError::NoPrivateLocation`] when the system names no private directory.
    /// [`TransportError::Directory`] when the project cannot be made canonical.
    pub fn of_project(project: &Path) -> Result<Self, TransportError> {
        let base = platform::private_base().ok_or(TransportError::NoPrivateLocation)?;
        let canonical = fs::canonicalize(project).map_err(|source| TransportError::Directory {
            path: project.to_path_buf(),
            source,
        })?;
        let key = Self::project_key(&canonical);
        let private_root = base.join(PRIVATE_PARENT_DIRECTORY);
        Ok(Self {
            path: private_root.join(ENDPOINTS_DIRECTORY).join(key),
            private_root: Some(private_root),
        })
    }

    /// Full SHA-256 identity of a native canonical path.
    /// Windows paths use little-endian UTF-16; Unix paths retain their raw bytes.
    fn project_key(canonical: &Path) -> String {
        let mut digest = Sha256::new();
        #[cfg(unix)]
        digest.update(canonical.as_os_str().as_bytes());
        #[cfg(windows)]
        for unit in canonical.as_os_str().encode_wide() {
            digest.update(unit.to_le_bytes());
        }
        base16ct::lower::encode_string(&digest.finalize())
    }

    /// The directory at `path`, chosen by the caller.
    #[must_use]
    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            private_root: None,
        }
    }

    /// The path of the directory.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Socket directory, separate from the complete project key in the default record path.
    pub(crate) fn socket_directory(&self) -> &Path {
        self.private_root.as_deref().unwrap_or(&self.path)
    }

    /// Creates private directories and verifies secure existing directories.
    /// Windows refuses reused private directories whose descriptors admit untrusted access.
    ///
    /// # Errors
    ///
    /// [`TransportError`] naming a creation, inspection or security failure.
    pub fn prepare(&self) -> Result<(), TransportError> {
        platform::prepare_directory(&self.path, self.private_root.as_deref()).map(drop)
    }

    /// Whether the endpoint uses the profile's private tree.
    #[cfg(windows)]
    pub(crate) const fn uses_private_root(&self) -> bool {
        self.private_root.is_some()
    }

    /// Retains the private directory objects while the daemon publishes and serves.
    #[cfg(windows)]
    pub(crate) fn prepare_guarded(&self) -> Result<Vec<fs::File>, TransportError> {
        platform::prepare_directory(&self.path, self.private_root.as_deref())
    }

    /// Reads the record after verifying the private directory tree.
    /// On Unix the owner and the mode of the directory are checked, whoever chose it.
    pub(crate) fn read_record(&self) -> Result<super::EndpointRecord, TransportError> {
        #[cfg(unix)]
        platform::verify_directory(&self.path, self.private_root.as_deref()).map_err(|error| {
            match error {
                TransportError::Directory { source, .. }
                    if source.kind() == std::io::ErrorKind::NotFound =>
                {
                    TransportError::NoDaemon {
                        path: super::EndpointRecord::path_in(&self.path),
                    }
                }
                error => error,
            }
        })?;
        #[cfg(windows)]
        if let Some(root) = self.private_root.as_deref() {
            let _guards =
                platform::guard_directory(&self.path, root).map_err(|error| match error {
                    TransportError::SecurityOpen { source, .. }
                        if source.kind() == std::io::ErrorKind::NotFound =>
                    {
                        TransportError::NoDaemon {
                            path: super::EndpointRecord::path_in(&self.path),
                        }
                    }
                    error => error,
                })?;
            return super::EndpointRecord::read_private(&self.path);
        }
        super::EndpointRecord::read(&self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::EndpointDirectory;

    #[test]
    fn a_project_directory_retains_the_complete_digest() {
        let project = tempfile::tempdir().unwrap();
        let directory = EndpointDirectory::of_project(project.path()).unwrap();
        let key = directory.path().file_name().unwrap().to_str().unwrap();

        assert_eq!(key.len(), 64);
        assert!(key.bytes().all(|byte| byte.is_ascii_hexdigit()));
    }

    #[test]
    fn lossy_equal_native_paths_keep_distinct_project_identities() {
        use std::ffi::OsString;
        use std::path::Path;

        #[cfg(unix)]
        use std::os::unix::ffi::OsStringExt;
        #[cfg(windows)]
        use std::os::windows::ffi::OsStringExt;

        #[cfg(unix)]
        let (first, second) = (
            OsString::from_vec(vec![b'x', 0xFF]),
            OsString::from_vec(vec![b'x', 0xFE]),
        );
        #[cfg(windows)]
        let (first, second) = (
            OsString::from_wide(&[0x0078, 0xD800]),
            OsString::from_wide(&[0x0078, 0xD801]),
        );
        assert_eq!(first.to_string_lossy(), second.to_string_lossy());
        assert_ne!(
            EndpointDirectory::project_key(Path::new(&first)),
            EndpointDirectory::project_key(Path::new(&second))
        );
    }

    #[test]
    fn default_socket_addresses_use_the_private_root_without_the_project_key() {
        let project = tempfile::tempdir().unwrap();
        let directory = EndpointDirectory::of_project(project.path()).unwrap();
        let expected = crate::platform::private_base()
            .unwrap()
            .join(crate::constants::PRIVATE_PARENT_DIRECTORY);

        assert_eq!(directory.socket_directory(), expected);
        assert_ne!(directory.socket_directory(), directory.path());
    }

    #[test]
    fn explicit_socket_addresses_use_the_caller_directory() {
        let chosen = tempfile::tempdir().unwrap();
        let directory = EndpointDirectory::at(chosen.path());

        assert_eq!(directory.socket_directory(), chosen.path());
    }

    #[test]
    fn a_project_has_one_directory_whichever_way_its_path_is_written() {
        let project = tempfile::tempdir().unwrap();
        let with_dot = project.path().join(".");

        let first = EndpointDirectory::of_project(project.path()).unwrap();
        let second = EndpointDirectory::of_project(&with_dot).unwrap();

        assert_eq!(first, second);
    }

    #[test]
    fn two_projects_have_two_directories() {
        let one = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();

        assert_ne!(
            EndpointDirectory::of_project(one.path()).unwrap(),
            EndpointDirectory::of_project(other.path()).unwrap()
        );
    }

    #[test]
    fn the_directory_of_a_project_is_not_in_the_project() {
        let project = tempfile::tempdir().unwrap();

        let directory = EndpointDirectory::of_project(project.path()).unwrap();

        assert!(!directory.path().starts_with(project.path()));
    }

    #[test]
    fn a_project_that_does_not_exist_has_no_directory() {
        let project = tempfile::tempdir().unwrap();

        let refused = EndpointDirectory::of_project(&project.path().join("absent"));

        assert!(refused.is_err());
    }
}
