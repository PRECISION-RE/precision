//! The identity of a project in the names and the records of its address.

use std::fs;
use std::path::Path;

#[cfg(unix)]
use std::os::unix::ffi::OsStrExt;
#[cfg(windows)]
use std::os::windows::ffi::OsStrExt;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::TransportError;

/// Which project a folder of an address and a record belong to.
///
/// Full SHA-256 of the canonical path of the project.
/// Windows paths are read as little-endian UTF-16; Unix paths keep their raw bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ProjectKey(String);

impl ProjectKey {
    /// The key of the project at `project`.
    ///
    /// # Errors
    ///
    /// [`TransportError::ProjectPath`] when the project cannot be made canonical.
    pub fn of(project: &Path) -> Result<Self, TransportError> {
        let canonical =
            fs::canonicalize(project).map_err(|source| TransportError::ProjectPath {
                path: project.to_path_buf(),
                source,
            })?;
        Ok(Self::of_canonical(&canonical))
    }

    fn of_canonical(canonical: &Path) -> Self {
        let mut digest = Sha256::new();
        #[cfg(unix)]
        digest.update(canonical.as_os_str().as_bytes());
        #[cfg(windows)]
        for unit in canonical.as_os_str().encode_wide() {
            digest.update(unit.to_le_bytes());
        }
        Self(base16ct::lower::encode_string(&digest.finalize()))
    }

    /// The text of the key.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::ProjectKey;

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
            ProjectKey::of_canonical(Path::new(&first)),
            ProjectKey::of_canonical(Path::new(&second))
        );
    }
}
