use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[cfg(windows)]
use super::RecordStagingDirectory;
use super::account_id::AccountId;
use super::endpoint_name::EndpointName;
use super::project_key::ProjectKey;
use super::random::random_hex;
use crate::constants::{
    ENDPOINT_NONCE_BYTES, HEX_CHARACTERS_PER_BYTE, MAX_RECORD_BYTES, RECORD_FILE_NAME,
};
use crate::error::TransportError;

/// What a running daemon publishes about its endpoint, in a file of the endpoint directory.
///
/// The daemon writes the record after it bound the endpoint, so a client that finds a record finds a name that is
/// already taken by the daemon. The nonce is shared by the record and the daemon alone: a client sends a challenge
/// and checks that the answer proves knowledge of the nonce, so a name alone never stands for an identity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EndpointRecord {
    name: EndpointName,
    nonce: String,
    account: AccountId,
    process: u32,
    project: ProjectKey,
}

/// The members of a record that names no project, the shape an older build writes.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(dead_code, reason = "the shape alone tells the record apart")]
struct RecordWithoutProject {
    name: EndpointName,
    nonce: String,
    account: AccountId,
    process: u32,
}

impl EndpointRecord {
    /// A record for a fresh endpoint of the process `process` running as `account`, serving `project`.
    ///
    /// # Errors
    ///
    /// [`TransportError::Random`] when the system gives no random bytes.
    pub fn new(
        name: EndpointName,
        account: AccountId,
        process: u32,
        project: ProjectKey,
    ) -> Result<Self, TransportError> {
        Ok(Self {
            name,
            nonce: random_hex(ENDPOINT_NONCE_BYTES)?,
            account,
            process,
            project,
        })
    }

    /// The name of the endpoint.
    #[must_use]
    pub const fn name(&self) -> &EndpointName {
        &self.name
    }

    /// The account the daemon runs as.
    #[must_use]
    pub const fn account(&self) -> &AccountId {
        &self.account
    }

    /// The number of the process that published the record.
    #[must_use]
    pub const fn process(&self) -> u32 {
        self.process
    }

    /// The project the daemon serves.
    #[must_use]
    pub const fn project(&self) -> &ProjectKey {
        &self.project
    }

    /// The answer a daemon holding this record's nonce gives to `challenge`.
    #[must_use]
    pub fn proof(&self, challenge: &str) -> String {
        let mut digest = Sha256::new();
        digest.update(self.nonce.as_bytes());
        digest.update([0_u8]);
        digest.update(challenge.as_bytes());
        base16ct::lower::encode_string(&digest.finalize())
    }

    /// Where the record of the endpoint directory `directory` is.
    #[must_use]
    pub fn path_in(directory: &Path) -> PathBuf {
        directory.join(RECORD_FILE_NAME)
    }

    /// Publishes a complete record through an exclusively created temporary file.
    /// Windows records receive a protected, user-only descriptor before the nonce is written.
    ///
    /// # Errors
    ///
    /// [`TransportError::PublishRecord`] when publication fails.
    /// [`TransportError`] when the Windows security descriptor cannot be established.
    pub fn publish(&self, directory: &Path) -> Result<(), TransportError> {
        self.publish_from(directory, directory).map(drop)
    }

    fn publish_from(&self, directory: &Path, staging: &Path) -> Result<fs::File, TransportError> {
        let path = Self::path_in(directory);
        let publish_error = |source| TransportError::PublishRecord {
            path: path.clone(),
            source,
        };
        let bytes = serde_json::to_vec(self).map_err(TransportError::RecordNotSerializable)?;
        #[cfg(windows)]
        let publication_path = fs::canonicalize(directory)
            .map_err(publish_error)?
            .join(RECORD_FILE_NAME);
        #[cfg(not(windows))]
        let publication_path = path.as_path();
        #[cfg(windows)]
        let staging = fs::canonicalize(staging).map_err(publish_error)?;
        let mut temporary = tempfile::Builder::new()
            .make_in(staging, |candidate| {
                let mut options = fs::OpenOptions::new();
                options.read(true).write(true).create_new(true);
                #[cfg(windows)]
                {
                    use std::os::windows::fs::OpenOptionsExt;
                    use windows_permissions::constants::AccessRights;
                    options
                        .access_mode((AccessRights::FileAllAccess & !AccessRights::Delete).bits())
                        .share_mode(
                            crate::constants::FILE_SHARE_READ
                                | crate::constants::FILE_SHARE_WRITE
                                | crate::constants::FILE_SHARE_DELETE,
                        );
                }
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    options.mode(crate::constants::OWNER_ONLY_RECORD_MODE);
                }
                options.open(candidate)
            })
            .map_err(publish_error)?;
        #[cfg(windows)]
        {
            let temporary_path = temporary.path().to_path_buf();
            crate::platform::restrict_record(temporary.as_file_mut(), &temporary_path)?;
        }
        temporary.write_all(&bytes).map_err(publish_error)?;
        temporary
            .persist(publication_path)
            .map_err(|error| publish_error(error.error))
    }

    /// Publishes and pins the fresh record object for the daemon's lifetime.
    #[cfg(windows)]
    pub(crate) fn publish_guarded(
        &self,
        directory: &super::EndpointDirectory,
    ) -> Result<fs::File, TransportError> {
        let staging = if directory.uses_private_root() {
            Some(crate::platform::record_staging_directory()?)
        } else {
            None
        };
        self.publish_staged(directory.path(), staging)
    }

    #[cfg(windows)]
    fn publish_staged(
        &self,
        directory: &Path,
        staging: Option<RecordStagingDirectory>,
    ) -> Result<fs::File, TransportError> {
        let path = Self::path_in(directory);
        let staging_path = staging
            .as_ref()
            .map_or(directory, RecordStagingDirectory::path);
        let published = self.publish_from(directory, staging_path)?;
        let pinned = match Self::pin_publication(&published, &path) {
            Ok(pinned) => pinned,
            Err(error) => {
                if let Err(cleanup) = Self::remove(directory) {
                    tracing::warn!(%cleanup, "the refused endpoint record could not be removed");
                }
                return Err(error);
            }
        };
        drop(staging);
        Ok(pinned)
    }

    #[cfg(windows)]
    fn pin_publication(published: &fs::File, path: &Path) -> Result<fs::File, TransportError> {
        use std::os::windows::fs::OpenOptionsExt;
        let pinned = fs::OpenOptions::new()
            .read(true)
            .share_mode(crate::constants::FILE_SHARE_READ | crate::constants::FILE_SHARE_WRITE)
            .custom_flags(crate::constants::FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)
            .map_err(|source| TransportError::SecurityOpen {
                path: path.to_path_buf(),
                source,
            })?;
        crate::platform::verify_record(&pinned, path)?;
        let identify = |file: &fs::File| -> Result<same_file::Handle, TransportError> {
            same_file::Handle::from_file(file.try_clone().map_err(|source| {
                TransportError::SecurityRead {
                    path: path.to_path_buf(),
                    source,
                }
            })?)
            .map_err(|source| TransportError::SecurityRead {
                path: path.to_path_buf(),
                source,
            })
        };
        if identify(published)? != identify(&pinned)? {
            return Err(TransportError::RecordReplaced {
                path: path.to_path_buf(),
            });
        }
        Ok(pinned)
    }

    /// Reads the record published in `directory`.
    ///
    /// # Errors
    ///
    /// [`TransportError::NoDaemon`] when no record is published.
    /// [`TransportError::LockHeldByAnotherAccount`] when this account cannot open the record.
    /// [`TransportError::RecordTooLarge`] when the record exceeds its size bound.
    /// [`TransportError::RecordOfAnOlderBuild`] when the record names no project.
    /// [`TransportError::RecordNotJson`] when its JSON is invalid.
    /// [`TransportError::RecordNonceLengthMismatch`] when the encoded nonce has the wrong length.
    /// [`TransportError::RecordNonceForbiddenCharacter`] when the nonce contains non-hexadecimal text.
    /// [`TransportError::ReadRecord`] for other read failures.
    pub fn read(directory: &Path) -> Result<Self, TransportError> {
        let path = Self::path_in(directory);
        let file = fs::File::open(&path).map_err(|source| Self::refused_open(&path, source))?;
        Self::read_from(file, &path)
    }

    /// Why the record at `path` was not opened.
    fn refused_open(path: &Path, source: io::Error) -> TransportError {
        match source.kind() {
            io::ErrorKind::NotFound => TransportError::NoDaemon {
                path: path.to_path_buf(),
            },
            io::ErrorKind::PermissionDenied => TransportError::LockHeldByAnotherAccount,
            _ => TransportError::ReadRecord {
                path: path.to_path_buf(),
                source,
            },
        }
    }

    /// Opens and verifies the private record before reading its nonce.
    #[cfg(windows)]
    pub(crate) fn read_private(directory: &Path) -> Result<Self, TransportError> {
        use crate::constants::{FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ};
        use std::os::windows::fs::OpenOptionsExt;
        let path = Self::path_in(directory);
        let file = fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&path)
            .map_err(|source| Self::refused_open(&path, source))?;
        crate::platform::verify_record(&file, &path)?;
        Self::read_from(file, &path)
    }

    fn read_from(file: fs::File, path: &Path) -> Result<Self, TransportError> {
        let mut bytes = Vec::new();
        file.take(MAX_RECORD_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|source| TransportError::ReadRecord {
                path: path.to_path_buf(),
                source,
            })?;
        if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_RECORD_BYTES {
            return Err(TransportError::RecordTooLarge {
                path: path.to_path_buf(),
            });
        }
        let record: Self = serde_json::from_slice(&bytes)
            .map_err(|source| Self::refused_content(&bytes, path, source))?;
        let expected = ENDPOINT_NONCE_BYTES * HEX_CHARACTERS_PER_BYTE;
        if record.nonce.len() != expected {
            return Err(TransportError::RecordNonceLengthMismatch {
                path: path.to_path_buf(),
                actual: record.nonce.len(),
                expected,
            });
        }
        if let Some(character) = record
            .nonce
            .chars()
            .find(|character| !character.is_ascii_hexdigit())
        {
            return Err(TransportError::RecordNonceForbiddenCharacter {
                path: path.to_path_buf(),
                character,
            });
        }
        Ok(record)
    }

    /// Why `bytes`, read from `path`, are not a record.
    fn refused_content(bytes: &[u8], path: &Path, source: serde_json::Error) -> TransportError {
        let path = path.to_path_buf();
        if serde_json::from_slice::<RecordWithoutProject>(bytes).is_ok() {
            TransportError::RecordOfAnOlderBuild { path }
        } else {
            TransportError::RecordNotJson { path, source }
        }
    }

    /// Removes the record published in `directory`; a record already gone is not an error.
    ///
    /// # Errors
    ///
    /// [`TransportError::PublishRecord`] when the file exists and cannot be removed.
    pub fn remove(directory: &Path) -> Result<(), TransportError> {
        let path = Self::path_in(directory);
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(source) => Err(TransportError::PublishRecord { path, source }),
        }
    }
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    use super::RecordStagingDirectory;
    use super::{EndpointName, EndpointRecord};
    use crate::endpoint::{AccountId, ProjectKey};
    use crate::error::TransportError;

    /// The members of a record that names no project, with a nonce of `character`.
    fn members(name: &str, nonce: &str) -> String {
        format!(r#""name":"{name}","nonce":"{nonce}","account":"uid:1","process":1"#)
    }

    /// A record with `nonce`, written as a daemon writes one.
    fn record_text(nonce: &str) -> String {
        format!(
            r#"{{{},"project":"{}"}}"#,
            members("precision-ab", nonce),
            "b".repeat(64)
        )
    }

    fn record() -> EndpointRecord {
        EndpointRecord::new(
            EndpointName::generate().unwrap(),
            AccountId::parse("S-1-5-21-1-2-3-1001").unwrap(),
            4242,
            ProjectKey::of(std::path::Path::new(".")).unwrap(),
        )
        .unwrap()
    }

    #[cfg(windows)]
    #[test]
    fn long_record_source_and_destination_publish_and_pin() {
        use std::os::windows::ffi::OsStrExt;

        let root = tempfile::tempdir().unwrap();
        let short = root.path().join("short");
        let mut deep = root.path().join("deep");
        while deep.as_os_str().encode_wide().count() < crate::constants::LONG_RECORD_DIRECTORY_UNITS
        {
            deep.push("record-path-component");
        }
        std::fs::create_dir_all(&short).unwrap();
        std::fs::create_dir_all(&deep).unwrap();
        for (directory, staging) in [(&short, &deep), (&deep, &short), (&deep, &deep)] {
            let expected = record();
            let published = expected.publish_from(directory, staging).unwrap();
            let pinned =
                EndpointRecord::pin_publication(&published, &EndpointRecord::path_in(directory))
                    .unwrap();
            drop(published);
            assert_eq!(EndpointRecord::read_private(directory).unwrap(), expected);
            drop(pinned);
            EndpointRecord::remove(directory).unwrap();
            assert!(std::fs::read_dir(staging).unwrap().next().is_none());
        }
    }

    #[cfg(windows)]
    #[test]
    fn failed_long_record_publication_retains_the_original_path_and_source() {
        use std::error::Error;
        use std::os::windows::ffi::OsStrExt;

        let root = tempfile::tempdir().unwrap();
        let mut directory = root.path().to_path_buf();
        while directory.as_os_str().encode_wide().count()
            < crate::constants::LONG_RECORD_DIRECTORY_UNITS
        {
            directory.push("record-path-component");
        }
        let path = EndpointRecord::path_in(&directory);
        std::fs::create_dir_all(&path).unwrap();
        let error = record().publish(&directory).unwrap_err();
        assert!(error.source().is_some());
        assert!(matches!(
            error,
            TransportError::PublishRecord { path: reported, source }
                if reported == path && source.raw_os_error().is_some()
                    && source.kind() != std::io::ErrorKind::NotFound
        ));
        assert!(path.is_dir());
        assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 1);
    }

    #[cfg(windows)]
    #[test]
    fn a_failed_record_publication_removes_its_guarded_staging_directory() {
        use std::os::windows::fs::OpenOptionsExt;

        let root = tempfile::tempdir().unwrap();
        let directory = tempfile::tempdir_in(root.path()).unwrap();
        std::fs::create_dir(EndpointRecord::path_in(directory.path())).unwrap();
        let staging = tempfile::tempdir_in(root.path()).unwrap();
        let staging_path = staging.path().to_path_buf();
        let guard = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(crate::constants::FILE_SHARE_READ | crate::constants::FILE_SHARE_WRITE)
            .custom_flags(crate::constants::FILE_FLAG_BACKUP_SEMANTICS)
            .open(staging.path())
            .unwrap();
        let mut staging = RecordStagingDirectory::new(staging);
        staging.retain(guard);
        let refused = record().publish_staged(directory.path(), Some(staging));
        assert!(
            matches!(refused, Err(TransportError::PublishRecord { .. })),
            "{refused:?}"
        );
        assert!(!staging_path.exists(), "{staging_path:?}");
    }

    #[cfg(windows)]
    #[test]
    fn a_substituted_victim_owned_record_is_not_returned_as_pinned() {
        let directory = tempfile::tempdir().unwrap();
        let alternative = tempfile::tempdir().unwrap();
        let original = record()
            .publish_from(directory.path(), directory.path())
            .unwrap();
        record().publish(alternative.path()).unwrap();
        let path = EndpointRecord::path_in(directory.path());
        std::fs::rename(EndpointRecord::path_in(alternative.path()), &path).unwrap();
        let refused = EndpointRecord::pin_publication(&original, &path);
        assert!(
            matches!(refused, Err(TransportError::RecordReplaced { .. })),
            "{refused:?}"
        );
    }

    #[test]
    fn a_published_record_reads_back_equal() {
        let directory = tempfile::tempdir().unwrap();
        let record = record();

        record.publish(directory.path()).unwrap();

        assert_eq!(EndpointRecord::read(directory.path()).unwrap(), record);
    }

    #[test]
    fn a_directory_without_a_record_tells_that_no_daemon_serves() {
        let directory = tempfile::tempdir().unwrap();

        let error = EndpointRecord::read(directory.path()).unwrap_err();

        assert!(
            matches!(error, TransportError::NoDaemon { .. }),
            "{error:?}"
        );
    }

    #[test]
    fn a_record_that_is_not_json_is_refused_with_its_path() {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(EndpointRecord::path_in(directory.path()), b"not json").unwrap();

        let error = EndpointRecord::read(directory.path()).unwrap_err();

        assert!(
            matches!(error, TransportError::RecordNotJson { .. }),
            "{error:?}"
        );
    }

    #[test]
    fn a_record_that_names_no_project_is_one_of_an_older_build() {
        let directory = tempfile::tempdir().unwrap();
        let path = EndpointRecord::path_in(directory.path());
        let text = format!("{{{}}}", members("precision-ab", &"a".repeat(64)));
        std::fs::write(&path, text).unwrap();

        let error = EndpointRecord::read(directory.path()).unwrap_err();

        assert!(
            matches!(&error, TransportError::RecordOfAnOlderBuild { path: read } if *read == path),
            "{error:?}"
        );
    }

    #[test]
    fn a_record_with_a_name_that_is_not_ours_is_refused() {
        let directory = tempfile::tempdir().unwrap();
        let text = format!("{{{}}}", members("../escape", &"a".repeat(64)));
        std::fs::write(EndpointRecord::path_in(directory.path()), text).unwrap();

        let error = EndpointRecord::read(directory.path()).unwrap_err();

        assert!(
            matches!(error, TransportError::RecordNotJson { .. }),
            "{error:?}"
        );
    }

    #[test]
    fn a_record_whose_nonce_is_not_hexadecimal_is_refused() {
        let directory = tempfile::tempdir().unwrap();
        let text = record_text(&"z".repeat(64));
        std::fs::write(EndpointRecord::path_in(directory.path()), text).unwrap();

        let error = EndpointRecord::read(directory.path()).unwrap_err();

        assert!(
            matches!(
                error,
                TransportError::RecordNonceForbiddenCharacter { character: 'z', .. }
            ),
            "{error:?}"
        );
    }

    #[test]
    fn a_nonce_length_mismatch_reports_both_lengths() {
        for nonce in ["", "a", &"a".repeat(65)] {
            let directory = tempfile::tempdir().unwrap();
            let text = record_text(nonce);
            std::fs::write(EndpointRecord::path_in(directory.path()), text).unwrap();

            let error = EndpointRecord::read(directory.path()).unwrap_err();

            assert!(
                matches!(error, TransportError::RecordNonceLengthMismatch {
                actual, expected: 64, ..
            } if actual == nonce.len()),
                "{error:?}"
            );
        }
    }

    #[test]
    fn a_record_that_is_too_large_is_refused() {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(EndpointRecord::path_in(directory.path()), vec![b' '; 5000]).unwrap();

        let error = EndpointRecord::read(directory.path()).unwrap_err();

        assert!(
            matches!(error, TransportError::RecordTooLarge { .. }),
            "{error:?}"
        );
    }

    #[test]
    fn the_proof_depends_on_the_nonce_and_on_the_challenge() {
        let first = record();
        let second = record();

        assert_eq!(first.proof("challenge"), first.proof("challenge"));
        assert_ne!(first.proof("challenge"), first.proof("another"));
        assert_ne!(first.proof("challenge"), second.proof("challenge"));
    }

    #[test]
    fn removing_a_record_twice_is_not_an_error() {
        let directory = tempfile::tempdir().unwrap();
        record().publish(directory.path()).unwrap();

        EndpointRecord::remove(directory.path()).unwrap();
        EndpointRecord::remove(directory.path()).unwrap();

        assert!(matches!(
            EndpointRecord::read(directory.path()),
            Err(TransportError::NoDaemon { .. })
        ));
    }
}
